//! A PHP Laravel session's data, and what it says about the signed-in user.

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use hmac::{Hmac, KeyInit, Mac};
use laravel_core::crypt::Encrypter;
use serde_json::{Map, Value};
use sha2::Sha256;
use subtle::ConstantTimeEq;

use crate::config::{CookieEncryption, PhpSessionConfig, Serialization};
use crate::cookie::{SESSION_ID_LENGTH, encrypt_cookie, login_key};
use crate::serialize::EncodeError;
use crate::set_cookie::SetCookie;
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

/// One PHP Laravel session: its id and its attributes as JSON.
///
/// Read with [`from_request`](Self::from_request) or [`load`](Self::load). Since 0.2 a session
/// can also be started ([`start`](Self::start), [`fresh`](Self::fresh)) and written back
/// ([`save`](Self::save), [`cookie_headers`](Self::cookie_headers)) exactly as PHP's
/// `StartSession` middleware does it for a guest. Logging in and out and regenerating the id
/// stay with PHP.
#[derive(Debug, Clone, PartialEq)]
pub struct PhpSession {
    id: String,
    attributes: Map<String, Value>,
    guard: String,
    guard_class: String,
    /// The value the store held when the session was loaded (database `payload`, Redis value,
    /// file contents); `None` for a session that is not stored yet.
    pub(crate) stored: Option<Vec<u8>>,
}

/// The operating system could not provide random bytes for a session id or a CSRF token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RandomError;

impl std::fmt::Display for RandomError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the operating system could not provide random bytes")
    }
}

impl std::error::Error for RandomError {}

/// `Str::random(40)` from the operating system's CSPRNG: letters and digits, as PHP's session ids
/// and CSRF tokens (`Store::generateSessionId()`, `Store::regenerateToken()`).
///
/// # Errors
///
/// Fails when the operating system cannot provide random bytes.
pub fn random_token() -> Result<String, RandomError> {
    laravel_core::str::try_random(SESSION_ID_LENGTH).map_err(|_| RandomError)
}

impl PhpSession {
    /// A session from its id and attributes, for the guard the configuration names. It counts as
    /// not stored yet: [`save`](Self::save) inserts it.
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
            stored: None,
        }
    }

    /// A new session as PHP's `Store::start()` begins one for a visitor without a session: a new
    /// random id and a new `_token`, both 40 letters and digits from the operating system's
    /// CSPRNG. Nothing is stored until [`save`](Self::save).
    ///
    /// # Errors
    ///
    /// Fails when the operating system cannot provide random bytes.
    pub fn fresh(config: &PhpSessionConfig) -> Result<Self, RandomError> {
        let mut attributes = Map::new();
        attributes.insert("_token".into(), Value::String(random_token()?));
        Ok(Self::new(random_token()?, attributes, config))
    }

    /// Whether the session was loaded from the store (`false` for a [`fresh`](Self::fresh) one).
    pub fn is_stored(&self) -> bool {
        self.stored.is_some()
    }

    /// Set an attribute (`$session->put($key, $value)` without dot paths).
    pub fn put(&mut self, key: impl Into<String>, value: Value) {
        self.attributes.insert(key.into(), value);
    }

    /// Remove an attribute (`$session->forget($key)` without dot paths), keeping the order of the
    /// others.
    pub fn forget(&mut self, key: &str) -> Option<Value> {
        self.attributes.shift_remove(key)
    }

    /// `StartSession::storeCurrentUrl()`: `_previous.url` and, when given, `_previous.route`, as
    /// PHP stores them after every `GET` page that is not an AJAX request or a prefetch. `url` is
    /// `$request->fullUrl()`.
    pub fn set_previous(&mut self, url: &str, route: Option<&str>) {
        set_dotted(
            &mut self.attributes,
            "_previous",
            "url",
            Value::String(url.into()),
        );
        if let Some(route) = route {
            set_dotted(
                &mut self.attributes,
                "_previous",
                "route",
                Value::String(route.into()),
            );
        }
    }

    /// Whether the session holds flash data: anything under `_flash.new` or `_flash.old`.
    pub fn has_flash_data(&self) -> bool {
        let Some(flash) = self.get("_flash") else {
            return false;
        };
        ["new", "old"].iter().any(|key| match flash.get(key) {
            None | Some(Value::Null) => false,
            Some(Value::Array(items)) => !items.is_empty(),
            Some(Value::Object(map)) => !map.is_empty(),
            Some(_) => true,
        })
    }

    /// `Store::ageFlashData()`, which `Store::save()` runs: forget the keys flashed for the
    /// previous request (`_flash.old`, dot paths included), make this request's (`_flash.new`)
    /// old, start a new list.
    pub fn age_flash_data(&mut self) {
        let old = self
            .get("_flash")
            .and_then(|flash| flash.get("old"))
            .cloned();
        for key in flash_keys(old.as_ref()) {
            forget_dotted(&mut self.attributes, &key);
        }
        let new = self
            .get("_flash")
            .and_then(|flash| flash.get("new"))
            .cloned()
            .unwrap_or(Value::Array(Vec::new()));
        set_dotted(&mut self.attributes, "_flash", "old", new);
        set_dotted(
            &mut self.attributes,
            "_flash",
            "new",
            Value::Array(Vec::new()),
        );
    }

    /// The session data as PHP's `Store::save()` hands it to the driver: the attributes in the
    /// configured serialization, then encrypted when `session.encrypt` is on. ([`save`](Self::save)
    /// runs [`age_flash_data`](Self::age_flash_data) first, as PHP does.)
    ///
    /// # Errors
    ///
    /// Fails for attributes PHP could not have written (objects read from `serialize()` data), and
    /// when encryption cannot get random bytes.
    pub fn encode_data(
        &self,
        config: &PhpSessionConfig,
        encrypter: &Encrypter,
    ) -> Result<String, WriteError> {
        let attributes = Value::Object(self.attributes.clone());
        let data = match config.serialization {
            Serialization::Json => crate::serialize::php_json_encode(&attributes)?,
            Serialization::Php => crate::serialize::php_serialize(&attributes)?,
        };
        if config.encrypt {
            // EncryptedStore: `encrypt($data)`, which serializes the string first.
            return encrypter
                .encrypt_string(&crate::serialize::php_serialize_string(&data))
                .map_err(|_| WriteError::Random);
        }
        Ok(data)
    }

    /// The `Set-Cookie` headers PHP sends with a page for this session, in PHP's order: the
    /// `XSRF-TOKEN` cookie (from the CSRF middleware, unless switched off in the configuration)
    /// and the session cookie, both encrypted as PHP's `EncryptCookies` does (the session cookie
    /// only with [`CookieEncryption::Php`] and [`CookieEncryption::DecryptedByFramework`]).
    ///
    /// `request_is_secure` decides `secure` when `session.secure` is not set, as Symfony does;
    /// `now` is the Unix time (`expires` and `Max-Age` count from it).
    ///
    /// # Errors
    ///
    /// Fails when the session has no `_token`, or when encryption cannot get random bytes.
    pub fn cookie_headers(
        &self,
        config: &PhpSessionConfig,
        encrypter: &Encrypter,
        request_is_secure: bool,
        now: i64,
    ) -> Result<Vec<String>, WriteError> {
        let options = &config.cookie_options;
        let lifetime = i64::try_from(config.lifetime.as_secs()).unwrap_or(i64::MAX);
        let expires = now.saturating_add(lifetime);
        let secure = options.secure.unwrap_or(request_is_secure);
        let mut headers = Vec::with_capacity(2);
        if options.xsrf_cookie {
            let token = self.token().ok_or(WriteError::NoToken)?;
            let value =
                encrypt_cookie("XSRF-TOKEN", token, encrypter).map_err(|_| WriteError::Random)?;
            headers.push(
                SetCookie {
                    name: "XSRF-TOKEN",
                    value: &value,
                    expires,
                    path: &options.path,
                    domain: options.domain.as_deref(),
                    secure,
                    http_only: false,
                    same_site: options.same_site.as_deref(),
                    partitioned: options.partitioned,
                }
                .header(now),
            );
        }
        let value = match config.cookie_encryption {
            CookieEncryption::Php | CookieEncryption::DecryptedByFramework => {
                encrypt_cookie(&config.cookie, &self.id, encrypter)
                    .map_err(|_| WriteError::Random)?
            }
            CookieEncryption::None => self.id.clone(),
        };
        headers.push(
            SetCookie {
                name: &config.cookie,
                value: &value,
                expires: if options.expire_on_close { 0 } else { expires },
                path: &options.path,
                domain: options.domain.as_deref(),
                secure,
                http_only: options.http_only,
                same_site: options.same_site.as_deref(),
                partitioned: options.partitioned,
            }
            .header(now),
        );
        Ok(headers)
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

/// Why a session could not be written the way PHP writes it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum WriteError {
    /// The attributes hold something PHP could not have written.
    Encode(EncodeError),
    /// The operating system could not provide random bytes.
    Random,
    /// The session has no `_token` for the `XSRF-TOKEN` cookie.
    NoToken,
}

impl std::fmt::Display for WriteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Encode(error) => error.fmt(f),
            Self::Random => RandomError.fmt(f),
            Self::NoToken => f.write_str("the session has no CSRF token"),
        }
    }
}

impl std::error::Error for WriteError {}

impl From<EncodeError> for WriteError {
    fn from(error: EncodeError) -> Self {
        Self::Encode(error)
    }
}

/// `Arr::set($attributes, "$key.$child", $value)` for one level: an existing `$key` keeps its
/// place; one that is not an array becomes an empty one first.
fn set_dotted(attributes: &mut Map<String, Value>, key: &str, child: &str, value: Value) {
    let entry = attributes
        .entry(key.to_owned())
        .or_insert_with(|| Value::Object(Map::new()));
    let map = php_array_mut(entry);
    map.insert(child.to_owned(), value);
}

/// A PHP array value as an object to write into: a list becomes an object with keys `0, 1, …`
/// (written back as a list by [`php_json_encode`](crate::serialize::php_json_encode) while they
/// stay that way), and anything else becomes an empty array, as `Arr::set` does.
fn php_array_mut(value: &mut Value) -> &mut Map<String, Value> {
    if let Value::Array(items) = value {
        let map = std::mem::take(items)
            .into_iter()
            .enumerate()
            .map(|(i, item)| (i.to_string(), item))
            .collect();
        *value = Value::Object(map);
    }
    if !value.is_object() {
        *value = Value::Object(Map::new());
    }
    match value {
        Value::Object(map) => map,
        _ => unreachable!("made an object above"),
    }
}

/// The keys listed under `_flash.old` or `_flash.new`.
fn flash_keys(list: Option<&Value>) -> Vec<String> {
    let values: Vec<&Value> = match list {
        Some(Value::Array(items)) => items.iter().collect(),
        Some(Value::Object(map)) => map.values().collect(),
        _ => Vec::new(),
    };
    values
        .into_iter()
        .filter_map(|v| match v {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        })
        .collect()
}

/// `Arr::forget($attributes, $key)`: a top-level key as it is, else its dot path.
fn forget_dotted(attributes: &mut Map<String, Value>, key: &str) {
    if attributes.shift_remove(key).is_some() {
        return;
    }
    let mut parts = key.split('.').peekable();
    let mut map = attributes;
    while let Some(part) = parts.next() {
        if parts.peek().is_none() {
            map.shift_remove(part);
            return;
        }
        match map.get_mut(part) {
            Some(Value::Object(child)) => map = child,
            _ => return,
        }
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

/// `DatabaseSessionHandler::getDefaultPayload()`: the `payload` column, `base64_encode($data)`.
pub fn encode_database_payload(data: &str) -> String {
    BASE64.encode(data.as_bytes())
}

/// The Redis value Laravel's cache store writes for session data: `serialize($data)` unless
/// `serialized` is false (`RedisStore::serialize()` leaves numbers alone, and session data
/// never is one).
pub fn encode_cache_value(data: &str, serialized: bool) -> String {
    if serialized {
        crate::serialize::php_serialize_string(data)
    } else {
        data.to_owned()
    }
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
