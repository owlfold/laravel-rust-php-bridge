//! A PHP Laravel session's data, and what it says about the signed-in user.

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use hmac::{Hmac, KeyInit, Mac};
use laravel_core::crypt::Encrypter;
use serde_json::{Map, Value};
use sha2::Sha256;
use subtle::ConstantTimeEq;

use crate::config::{PhpSessionConfig, Serialization};
use crate::cookie::login_key;
use crate::unserialize::{unserialize, unserialize_string};

/// A user identifier as PHP stored it: Laravel keeps whatever `getAuthIdentifier()` returned.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum UserId {
    /// An integer key, such as an auto-increment `id`. Digits stored as a string read as this too.
    Int(i64),
    /// Any other key, such as a UUID or ULID.
    String(String),
}

impl UserId {
    /// The integer key, if it is one.
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Int(id) => Some(*id),
            Self::String(_) => None,
        }
    }

    fn from_value(value: &Value) -> Option<Self> {
        match value {
            Value::Number(n) => n.as_i64().map(Self::Int),
            Value::String(s) if s.is_empty() => None,
            Value::String(s) if s.bytes().all(|b| b.is_ascii_digit()) => s
                .parse()
                .ok()
                .map(Self::Int)
                .or_else(|| Some(Self::String(s.clone()))),
            Value::String(s) => Some(Self::String(s.clone())),
            _ => None,
        }
    }
}

impl std::fmt::Display for UserId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Int(id) => write!(f, "{id}"),
            Self::String(id) => f.write_str(id),
        }
    }
}

/// One PHP Laravel session, read: its id and its attributes as JSON.
///
/// Read only. Logging in and out, regenerating the id, flashing data and refreshing the session's
/// last activity stay with PHP: a Rust service that wrote the session would race PHP for it.
#[derive(Debug, Clone, PartialEq)]
pub struct PhpSession {
    id: String,
    attributes: Map<String, Value>,
    guard: String,
    guard_class: String,
}

impl PhpSession {
    /// A session from its id and attributes, for the guard the configuration names.
    pub fn new(
        id: impl Into<String>,
        attributes: Map<String, Value>,
        config: &PhpSessionConfig,
    ) -> Self {
        Self {
            id: id.into(),
            attributes,
            guard: config.guard.clone(),
            guard_class: config.guard_class.clone(),
        }
    }

    /// The session id.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// All attributes.
    pub fn all(&self) -> &Map<String, Value> {
        &self.attributes
    }

    /// One attribute. Dots are not paths: `get("_previous")` then index into it.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.attributes.get(key)
    }

    /// The CSRF token: `_token`.
    pub fn token(&self) -> Option<&str> {
        self.get("_token").and_then(Value::as_str)
    }

    /// The previous URL: `_previous.url`.
    pub fn previous_url(&self) -> Option<&str> {
        self.get("_previous")?.get("url")?.as_str()
    }

    /// The signed-in user of the configured guard (`web` by default).
    pub fn user_id(&self) -> Option<UserId> {
        self.user_id_for(&self.guard)
    }

    /// The signed-in user of another guard of the same class.
    pub fn user_id_for(&self, guard: &str) -> Option<UserId> {
        self.get(&login_key(guard, &self.guard_class))
            .and_then(UserId::from_value)
            .filter(|id| id.as_i64().is_none_or(|n| n > 0))
    }

    /// Whether the session still belongs to the user's current password, as PHP's
    /// `AuthenticateSession` middleware checks it: `password_hash_{guard}` must be the
    /// `hmac_sha256` of the user's password hash with the application key, or (sessions from before
    /// Laravel 11) the password hash itself.
    ///
    /// `user_password_hash` is the user's `password` column. `app_key` is PHP's `APP_KEY` exactly as
    /// written, with its `base64:` prefix. `None` when the session has no stored hash: PHP stores
    /// it on the next request, so only routes behind `AuthenticateSession` need this check.
    pub fn password_hash_matches(&self, user_password_hash: &str, app_key: &str) -> Option<bool> {
        let stored = self
            .get(&format!("password_hash_{}", self.guard))?
            .as_str()?;
        Some(password_hash_matches(stored, user_password_hash, app_key))
    }
}

/// `AuthenticateSession::validatePasswordHash()`: whether `stored` (from the session or the
/// remember-me cookie) is `hmac_sha256(user_password_hash, app_key)` or `user_password_hash`.
/// Compared in constant time.
pub fn password_hash_matches(stored: &str, user_password_hash: &str, app_key: &str) -> bool {
    let Ok(mut mac) = <Hmac<Sha256> as KeyInit>::new_from_slice(app_key.as_bytes()) else {
        return false;
    };
    mac.update(user_password_hash.as_bytes());
    let expected = hex::encode(mac.finalize().into_bytes());
    bool::from(expected.as_bytes().ct_eq(stored.as_bytes()))
        || bool::from(user_password_hash.as_bytes().ct_eq(stored.as_bytes()))
}

/// The session data as a driver handed it to PHP's `Store` (the database payload already
/// base64-decoded, the cache value already unserialized), turned into attributes:
/// decrypted when `session.encrypt` is on, then read with the configured serialization.
///
/// `None` when PHP would start an empty session instead: data that does not decrypt, or is not an
/// array in the configured format. An empty string is a session without attributes.
pub fn decode_data(
    data: &[u8],
    config: &PhpSessionConfig,
    encrypter: &Encrypter,
) -> Option<Map<String, Value>> {
    let decrypted;
    let data = if config.encrypt {
        // EncryptedStore: `encrypt($data)` serializes the string first.
        let plain = encrypter
            .decrypt_string(std::str::from_utf8(data).ok()?.trim())
            .ok()?;
        decrypted = unserialize_string(plain.as_bytes())?;
        decrypted.as_bytes()
    } else {
        data
    };
    if data.is_empty() {
        return Some(Map::new());
    }
    let value = match config.serialization {
        Serialization::Json => serde_json::from_slice(data).ok()?,
        Serialization::Php => unserialize(data).ok()?,
    };
    match value {
        Value::Object(map) => Some(map),
        // An empty PHP array.
        Value::Array(items) if items.is_empty() => Some(Map::new()),
        _ => None,
    }
}

/// The `payload` column of PHP's `sessions` table: base64 of the session data.
pub fn decode_database_payload(payload: &str) -> Option<Vec<u8>> {
    BASE64.decode(payload.trim()).ok()
}

/// A Redis value written by Laravel's cache store: `serialize($data)` unless `serialized` is false.
pub fn decode_cache_value(value: &[u8], serialized: bool) -> Option<Vec<u8>> {
    if serialized {
        unserialize_string(value).map(String::into_bytes)
    } else {
        Some(value.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Driver;
    use laravel_core::crypt::Cipher;
    use serde_json::json;

    fn config() -> PhpSessionConfig {
        PhpSessionConfig::new(Driver::database())
    }

    fn encrypter() -> Encrypter {
        Encrypter::new([7; 32], Cipher::Aes256Cbc).unwrap()
    }

    #[test]
    fn reads_user_ids_php_stores() {
        let key = login_key("web", crate::config::DEFAULT_GUARD_CLASS);
        let session = |value: Value| {
            let mut map = Map::new();
            map.insert(key.clone(), value);
            PhpSession::new("x".repeat(40), map, &config())
        };
        assert_eq!(session(json!(42)).user_id(), Some(UserId::Int(42)));
        assert_eq!(session(json!("42")).user_id(), Some(UserId::Int(42)));
        assert_eq!(
            session(json!("01J9ZQ")).user_id(),
            Some(UserId::String("01J9ZQ".into()))
        );
        assert_eq!(session(json!("")).user_id(), None);
        assert_eq!(session(json!(0)).user_id(), None);
        assert_eq!(session(json!(-3)).user_id(), None);
        assert_eq!(session(json!(1.5)).user_id(), None);
        assert_eq!(session(json!(null)).user_id(), None);
        assert_eq!(session(json!(42)).user_id_for("admin"), None);
    }

    #[test]
    fn decodes_both_serializations() {
        let json_config = config().serialization(Serialization::Json);
        assert_eq!(
            decode_data(br#"{"_token":"t"}"#, &json_config, &encrypter()),
            Some(json!({"_token": "t"}).as_object().unwrap().clone())
        );
        assert_eq!(
            decode_data(br#"a:1:{s:6:"_token";s:1:"t";}"#, &config(), &encrypter()),
            Some(json!({"_token": "t"}).as_object().unwrap().clone())
        );
        assert_eq!(decode_data(b"", &config(), &encrypter()), Some(Map::new()));
        assert_eq!(
            decode_data(b"a:0:{}", &config(), &encrypter()),
            Some(Map::new())
        );
        assert_eq!(decode_data(b"i:3;", &config(), &encrypter()), None);
        assert_eq!(decode_data(br#"{"a":1}"#, &config(), &encrypter()), None);
    }

    #[test]
    fn password_hashes_as_authenticate_session_checks_them() {
        let key = "base64:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
        let password = "$2y$12$abcdefghijklmnopqrstuv";
        let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(key.as_bytes()).unwrap();
        mac.update(password.as_bytes());
        let stored = hex::encode(mac.finalize().into_bytes());
        assert!(password_hash_matches(&stored, password, key));
        assert!(password_hash_matches(password, password, key));
        assert!(!password_hash_matches(&stored, "$2y$12$other", key));
        assert!(!password_hash_matches(&stored, password, "base64:other"));
    }
}
