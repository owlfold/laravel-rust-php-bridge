//! A stored value, decoded the way PHP's cache stores decode it.

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use owlfold_laravel_php_session::unserialize::unserialize;
use serde_json::Value;

use crate::config::Store;

/// The stored string as PHP's store hands it to `unserialize()`: for the `database` store, a value
/// without `:` or `;` is base64 (`DatabaseStore` encodes a `serialize()` result containing a NUL
/// byte that way on PostgreSQL and SQLite; a real `serialize()` result always has `:` or `;`).
/// `None` when such a value is not valid base64.
pub fn decode_raw(stored: &str, store: &Store) -> Option<Vec<u8>> {
    match store {
        Store::Database { .. } if !stored.contains([':', ';']) => BASE64.decode(stored).ok(),
        _ => Some(stored.as_bytes().to_vec()),
    }
}

/// The value PHP's `Cache::get()` returns for a stored string, as JSON:
///
/// - `redis` store: a numeric string is returned as it is (as a JSON string, like PHP's `"5"`);
/// - everything else is read from PHP's `serialize()` format (objects stay data; see
///   [`owlfold_laravel_php_session::unserialize`]);
/// - a stored `null`, or a value PHP could not unserialize, is `None`, as `Cache::get()` gives
///   `null` for both.
///
/// ```
/// use owlfold_laravel_php_cache::{Store, decode};
/// use serde_json::json;
///
/// assert_eq!(decode("b:1;", &Store::redis()), Some(json!(true)));
/// assert_eq!(decode("5", &Store::redis()), Some(json!("5")));
/// assert_eq!(decode("a:1:{s:1:\"a\";i:1;}", &Store::database()), Some(json!({"a": 1})));
/// assert_eq!(decode("N;", &Store::database()), None);
/// ```
pub fn decode(stored: &str, store: &Store) -> Option<Value> {
    if matches!(store, Store::Redis { .. }) && is_numeric(stored) {
        return Some(Value::String(stored.to_owned()));
    }
    let bytes = decode_raw(stored, store)?;
    unserialize(&bytes).ok().filter(|v| !v.is_null())
}

/// PHP 8's `is_numeric()`: optional leading and trailing whitespace, a sign, digits with an
/// optional fraction, an optional exponent. Hex, binary and `_` separators are not numeric.
///
/// ```
/// use owlfold_laravel_php_cache::is_numeric;
///
/// assert!(is_numeric("42") && is_numeric(" -1.5e3 ") && is_numeric(".5"));
/// assert!(!is_numeric("0x1A") && !is_numeric("1_000") && !is_numeric("") && !is_numeric("1e"));
/// ```
pub fn is_numeric(value: &str) -> bool {
    // PHP's whitespace for numeric strings: space, \t, \n, \r, \v, \f.
    let ws = |c: char| matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{0B}' | '\u{0C}');
    let s = value.trim_matches(ws).as_bytes();
    let mut i = 0;
    if s.first().is_some_and(|b| *b == b'+' || *b == b'-') {
        i += 1;
    }
    let int_start = i;
    while s.get(i).is_some_and(u8::is_ascii_digit) {
        i += 1;
    }
    let mut digits = i - int_start;
    if s.get(i) == Some(&b'.') {
        i += 1;
        let frac_start = i;
        while s.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        digits += i - frac_start;
    }
    if digits == 0 {
        return false;
    }
    if s.get(i).is_some_and(|b| *b == b'e' || *b == b'E') {
        i += 1;
        if s.get(i).is_some_and(|b| *b == b'+' || *b == b'-') {
            i += 1;
        }
        let exp_start = i;
        while s.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        if i == exp_start {
            return false;
        }
    }
    i == s.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn database_values_with_a_nul_byte_are_base64() {
        // serialize() of an object with a protected property has NUL bytes: PHP stores it as base64.
        let serialized = "O:3:\"Foo\":1:{s:6:\"\0*\0bar\";i:1;}";
        let stored = BASE64.encode(serialized);
        assert_eq!(
            decode_raw(&stored, &Store::database()).unwrap(),
            serialized.as_bytes()
        );
        assert_eq!(
            decode(&stored, &Store::database()),
            Some(json!({"__class": "Foo", "bar": 1}))
        );
        // Redis keeps the bytes as they are.
        assert_eq!(decode_raw("abc", &Store::redis()).unwrap(), b"abc");
        assert_eq!(decode_raw("not base64!", &Store::database()), None);
    }

    #[test]
    fn numbers_on_redis_are_plain() {
        assert_eq!(decode("12", &Store::redis()), Some(json!("12")));
        assert_eq!(decode("i:12;", &Store::database()), Some(json!(12)));
        assert_eq!(decode("garbage", &Store::redis()), None);
    }
}
