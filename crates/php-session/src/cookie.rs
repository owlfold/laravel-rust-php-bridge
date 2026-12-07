//! The session cookie and the remember-me cookie, as PHP Laravel writes them.
//!
//! PHP's `EncryptCookies` stores `encrypt(prefix . value)`, where the prefix is
//! `hmac_sha1(cookie_name . "v2", key) . "|"` (`Illuminate\Cookie\CookieValuePrefix`): a value
//! moved to another cookie name does not decrypt. Laravel Rust encrypts the same way, with the same
//! `APP_KEY`, `APP_PREVIOUS_KEYS` and `APP_CIPHER`, so its [`Encrypter`] reads PHP's cookies.

use hmac::{Hmac, KeyInit, Mac};
use laravel_core::crypt::Encrypter;
use sha1::{Digest, Sha1};

use crate::config::{CookieEncryption, PhpSessionConfig};

/// `Store::SESSION_ID_LENGTH`.
pub const SESSION_ID_LENGTH: usize = 40;

/// `Store::isValidId()`: 40 ASCII letters and digits. PHP starts a new session for anything else.
pub fn is_valid_id(id: &str) -> bool {
    id.len() == SESSION_ID_LENGTH && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// The value of a cookie PHP's `EncryptCookies` encrypted, checked against the cookie's name with
/// the current key and each previous key. `None` when it does not decrypt, or was made for
/// another cookie.
pub fn decrypt_cookie(name: &str, value: &str, encrypter: &Encrypter) -> Option<String> {
    let plain = encrypter.decrypt_string(value).ok()?;
    encrypter
        .keys()
        .find_map(|key| plain.strip_prefix(cookie_prefix(name, key).as_str()))
        .map(str::to_owned)
}

/// A cookie value PHP's `EncryptCookies` accepts: `encrypt(prefix . value)` without serializing,
/// the prefix being `hmac_sha1(name . "v2", key) . "|"` with the current key, as PHP encrypts the
/// cookies of a response.
///
/// # Errors
///
/// Fails when the operating system cannot provide random bytes for the IV.
pub fn encrypt_cookie(
    name: &str,
    value: &str,
    encrypter: &Encrypter,
) -> Result<String, laravel_core::crypt::EncryptError> {
    encrypter.encrypt_string(&format!("{}{value}", cookie_prefix(name, encrypter.key())))
}

/// `CookieValuePrefix::create()`: `hmac_sha1(name . "v2", key) . "|"`.
fn cookie_prefix(name: &str, key: &[u8]) -> String {
    // HMAC takes keys of any length, so this never fails.
    let mut mac = <Hmac<Sha1> as KeyInit>::new_from_slice(key).unwrap_or_else(|_| unreachable!());
    mac.update(name.as_bytes());
    mac.update(b"v2");
    format!("{}|", hex::encode(mac.finalize().into_bytes()))
}

/// The session id in a session cookie's value, read as the configuration says it arrives.
/// `None` for anything PHP would not accept as a session id.
pub fn session_id(
    cookie_value: &str,
    config: &PhpSessionConfig,
    encrypter: &Encrypter,
) -> Option<String> {
    let id = match config.cookie_encryption {
        CookieEncryption::Php => decrypt_cookie(&config.cookie, cookie_value, encrypter)?,
        CookieEncryption::DecryptedByFramework | CookieEncryption::None => cookie_value.to_owned(),
    };
    is_valid_id(&id).then_some(id)
}

/// `sha1` of a guard's class, the suffix of its session and cookie names.
pub fn guard_hash(guard_class: &str) -> String {
    hex::encode(Sha1::digest(guard_class.as_bytes()))
}

/// `SessionGuard::getName()`: the session key of a guard's user, `login_web_59ba36ad…`.
pub fn login_key(guard: &str, guard_class: &str) -> String {
    format!("login_{guard}_{}", guard_hash(guard_class))
}

/// `SessionGuard::getRecallerName()`: the remember-me cookie of a guard, `remember_web_59ba36ad…`.
pub fn recaller_name(guard: &str, guard_class: &str) -> String {
    format!("remember_{guard}_{}", guard_hash(guard_class))
}

/// A remember-me cookie, decrypted: `id|token|hash` (`Illuminate\Auth\Recaller`).
///
/// It proves nothing by itself: PHP logs the user in only when `token` matches the user's
/// `remember_token` column. To trust it, check that, and the [`password_hash`](Self::password_hash)
/// with [`password_hash_matches`](crate::password_hash_matches).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recaller {
    /// The user's identifier.
    pub id: String,
    /// The user's `remember_token`.
    pub token: String,
    /// `hmac_sha256` of the user's password hash at login (Laravel 11+); empty in older cookies.
    pub password_hash: String,
}

impl Recaller {
    /// `Recaller::valid()`: at least three `|`-separated parts, the first two not blank.
    pub fn parse(value: &str) -> Option<Self> {
        let mut parts = value.splitn(3, '|');
        let id = parts.next()?;
        let token = parts.next()?;
        let rest = parts.next()?;
        if id.trim().is_empty() || token.trim().is_empty() {
            return None;
        }
        // `explode('|', $recaller, 4)[2]`: the hash ends at the next `|`, if any.
        let password_hash = rest.split('|').next().unwrap_or_default();
        Some(Self {
            id: id.to_owned(),
            token: token.to_owned(),
            password_hash: password_hash.to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::DEFAULT_GUARD_CLASS;

    #[test]
    fn session_ids_are_forty_letters_and_digits() {
        assert!(is_valid_id(&"aZ09".repeat(10)));
        assert!(!is_valid_id(&"a".repeat(39)));
        assert!(!is_valid_id(&"a".repeat(41)));
        assert!(!is_valid_id(&format!("{}-", "a".repeat(39))));
        assert!(!is_valid_id(&format!("{}я", "a".repeat(38))));
    }

    #[test]
    fn keys_of_the_default_guard() {
        assert_eq!(
            login_key("web", DEFAULT_GUARD_CLASS),
            "login_web_59ba36addc2b2f9401580f014c7f58ea4e30989d"
        );
        assert_eq!(
            recaller_name("web", DEFAULT_GUARD_CLASS),
            "remember_web_59ba36addc2b2f9401580f014c7f58ea4e30989d"
        );
    }

    #[test]
    fn remember_cookies() {
        assert_eq!(
            Recaller::parse("42|tok|hash"),
            Some(Recaller {
                id: "42".into(),
                token: "tok".into(),
                password_hash: "hash".into()
            })
        );
        assert_eq!(Recaller::parse("42|tok|").unwrap().password_hash, "");
        assert_eq!(
            Recaller::parse("42|tok|h|extra").unwrap().password_hash,
            "h"
        );
        assert_eq!(Recaller::parse("42|tok"), None);
        assert_eq!(Recaller::parse(" |tok|h"), None);
        assert_eq!(Recaller::parse("42| |h"), None);
    }
}
