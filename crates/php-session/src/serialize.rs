//! Session data written the way PHP Laravel writes it: `json_encode()` with PHP's default flags,
//! or `serialize()`.
//!
//! The values are [`serde_json::Value`]s, as [`unserialize`](crate::unserialize) and
//! [`decode_data`](crate::session::decode_data) read them, so data read from a PHP session is
//! written back in the same shape:
//!
//! - a JSON object whose keys are `"0"`, `"1"`, … in that order is a PHP list, and an empty
//!   object is an empty PHP array: both are written as `[…]`, as PHP writes the array it read;
//! - strings are escaped as `json_encode()` escapes them by default: `\/`, and `\uXXXX` for
//!   everything outside ASCII;
//! - objects read from `serialize()` data (`"__class"`, `"__serialized"`, `"__enum"`) cannot be
//!   written back: no PHP class is ever created here.

use serde_json::{Map, Number, Value};

/// A value that cannot be written the way PHP would write it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodeError {
    /// What could not be written.
    pub message: &'static str,
}

impl std::fmt::Display for EncodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "cannot write the session data as PHP does: {}",
            self.message
        )
    }
}

impl std::error::Error for EncodeError {}

/// `json_encode($value)` with PHP's default flags (and `JSON_INVALID_UTF8_SUBSTITUTE`, which
/// changes nothing for Rust strings): what `Store::save()` writes with `'serialization' => 'json'`.
///
/// ```
/// use owlfold_laravel_php_session::serialize::php_json_encode;
/// use serde_json::json;
///
/// let data = json!({"_previous": {"url": "https://example.com/ü"}, "_flash": {"old": [], "new": {}}});
/// assert_eq!(
///     php_json_encode(&data)?,
///     r#"{"_previous":{"url":"https:\/\/example.com\/\u00fc"},"_flash":{"old":[],"new":[]}}"#,
/// );
/// # Ok::<(), owlfold_laravel_php_session::serialize::EncodeError>(())
/// ```
///
/// # Errors
///
/// Fails for objects read from PHP's `serialize()` data, which JSON sessions never hold.
pub fn php_json_encode(value: &Value) -> Result<String, EncodeError> {
    php_json_encode_with(value, JsonOptions::default())
}

/// The `json_encode()` flags that change how strings are escaped. The default is PHP's default
/// (no flags); [`JsonOptions::BLADE`] is Blade's `@json`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // one field per PHP flag
pub struct JsonOptions {
    /// `JSON_UNESCAPED_SLASHES`: `/` as it is, not `\/`.
    pub unescaped_slashes: bool,
    /// `JSON_UNESCAPED_UNICODE`: characters outside ASCII as they are (U+2028 and U+2029 stay
    /// escaped, as in PHP).
    pub unescaped_unicode: bool,
    /// `JSON_HEX_TAG`: `<` and `>` as `\u003C` and `\u003E`.
    pub hex_tag: bool,
    /// `JSON_HEX_AMP`: `&` as `\u0026`.
    pub hex_amp: bool,
    /// `JSON_HEX_APOS`: `'` as `\u0027`.
    pub hex_apos: bool,
    /// `JSON_HEX_QUOT`: `"` as `\u0022`.
    pub hex_quot: bool,
}

impl JsonOptions {
    /// Blade's `@json($value)`: `JSON_HEX_TAG | JSON_HEX_APOS | JSON_HEX_AMP | JSON_HEX_QUOT`.
    pub const BLADE: Self = Self {
        unescaped_slashes: false,
        unescaped_unicode: false,
        hex_tag: true,
        hex_amp: true,
        hex_apos: true,
        hex_quot: true,
    };
}

/// `json_encode($value, $flags)` for the flags in [`JsonOptions`].
///
/// ```
/// use owlfold_laravel_php_session::serialize::{JsonOptions, php_json_encode_with};
/// use serde_json::json;
///
/// assert_eq!(
///     php_json_encode_with(&json!({"a": "<b>'&\""}), JsonOptions::BLADE)?,
///     r#"{"a":"\u003Cb\u003E\u0027\u0026\u0022"}"#,
/// );
/// # Ok::<(), owlfold_laravel_php_session::serialize::EncodeError>(())
/// ```
///
/// # Errors
///
/// Fails for objects read from PHP's `serialize()` data.
pub fn php_json_encode_with(value: &Value, options: JsonOptions) -> Result<String, EncodeError> {
    let mut out = String::new();
    json_value(value, &mut out, 0, options)?;
    Ok(out)
}

/// `serialize($value)`: what `Store::save()` writes with `'serialization' => 'php'`.
///
/// ```
/// use owlfold_laravel_php_session::serialize::php_serialize;
/// use serde_json::json;
///
/// assert_eq!(
///     php_serialize(&json!({"_token": "abc", "items": [7, 8]}))?,
///     r#"a:2:{s:6:"_token";s:3:"abc";s:5:"items";a:2:{i:0;i:7;i:1;i:8;}}"#,
/// );
/// # Ok::<(), owlfold_laravel_php_session::serialize::EncodeError>(())
/// ```
///
/// # Errors
///
/// Fails for objects read from PHP's `serialize()` data (`"__class"` and the like): writing them
/// back would need the PHP class.
pub fn php_serialize(value: &Value) -> Result<String, EncodeError> {
    let mut out = String::new();
    serialize_value(value, &mut out, 0)?;
    Ok(out)
}

/// `serialize($string)`: `s:<bytes>:"<string>";`, as Laravel's encrypter and cache store a string.
pub fn php_serialize_string(value: &str) -> String {
    format!("s:{}:\"{value}\";", value.len())
}

const MAX_DEPTH: usize = crate::unserialize::MAX_DEPTH;

fn too_deep() -> EncodeError {
    EncodeError {
        message: "nested deeper than PHP sessions are read",
    }
}

fn php_object(map: &Map<String, Value>) -> Result<(), EncodeError> {
    if ["__class", "__serialized", "__enum"]
        .iter()
        .any(|key| map.contains_key(*key))
    {
        return Err(EncodeError {
            message: "a PHP object read from serialize() data",
        });
    }
    Ok(())
}

/// Whether PHP reads this object as a list: keys `0, 1, 2, …` in order (or no keys at all).
fn is_php_list(map: &Map<String, Value>) -> bool {
    map.keys()
        .enumerate()
        .all(|(i, key)| key.parse::<usize>().ok() == Some(i) && key == &i.to_string())
}

fn json_value(
    value: &Value,
    out: &mut String,
    depth: usize,
    options: JsonOptions,
) -> Result<(), EncodeError> {
    if depth > MAX_DEPTH {
        return Err(too_deep());
    }
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(&json_number(n)),
        Value::String(s) => json_string(s, out, options),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                json_value(item, out, depth + 1, options)?;
            }
            out.push(']');
        }
        Value::Object(map) => {
            php_object(map)?;
            if is_php_list(map) {
                out.push('[');
                for (i, item) in map.values().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    json_value(item, out, depth + 1, options)?;
                }
                out.push(']');
            } else {
                out.push('{');
                for (i, (key, item)) in map.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    json_string(key, out, options);
                    out.push(':');
                    json_value(item, out, depth + 1, options)?;
                }
                out.push('}');
            }
        }
    }
    Ok(())
}

/// `json_encode()` writes a float with the fewest digits that read back the same, and a whole
/// float without `.0` (no `JSON_PRESERVE_ZERO_FRACTION`): `1.0` is `1`.
fn json_number(n: &Number) -> String {
    match n.as_f64() {
        Some(f)
            if !n.is_i64()
                && !n.is_u64()
                && f.is_finite()
                && f.fract() == 0.0
                && f.abs() < 1e15 =>
        {
            format!("{f:.0}")
        }
        _ => n.to_string(),
    }
}

fn json_string(s: &str, out: &mut String, options: JsonOptions) {
    use std::fmt::Write;
    out.push('"');
    for c in s.chars() {
        match c {
            '"' if options.hex_quot => out.push_str("\\u0022"),
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '/' if !options.unescaped_slashes => out.push_str("\\/"),
            '<' if options.hex_tag => out.push_str("\\u003C"),
            '>' if options.hex_tag => out.push_str("\\u003E"),
            '&' if options.hex_amp => out.push_str("\\u0026"),
            '\'' if options.hex_apos => out.push_str("\\u0027"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_ascii() && !c.is_ascii_control() => out.push(c),
            '\u{7F}' => out.push(c),
            c if options.unescaped_unicode
                && !c.is_ascii()
                && c != '\u{2028}'
                && c != '\u{2029}' =>
            {
                out.push(c);
            }
            c => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    // Writing to a String cannot fail.
                    let _ = write!(out, "\\u{unit:04x}");
                }
            }
        }
    }
    out.push('"');
}

fn serialize_value(value: &Value, out: &mut String, depth: usize) -> Result<(), EncodeError> {
    use std::fmt::Write;
    if depth > MAX_DEPTH {
        return Err(too_deep());
    }
    match value {
        Value::Null => out.push_str("N;"),
        Value::Bool(b) => out.push_str(if *b { "b:1;" } else { "b:0;" }),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                let _ = write!(out, "i:{i};");
            } else if let Some(u) = n.as_u64() {
                // Beyond PHP_INT_MAX PHP has a float, as rounded as this one.
                #[allow(clippy::cast_precision_loss)]
                let float = u as f64;
                let _ = write!(out, "d:{};", php_float(float));
            } else {
                let _ = write!(out, "d:{};", php_float(n.as_f64().unwrap_or(0.0)));
            }
        }
        Value::String(s) => out.push_str(&php_serialize_string(s)),
        Value::Array(items) => {
            let _ = write!(out, "a:{}:{{", items.len());
            for (i, item) in items.iter().enumerate() {
                let _ = write!(out, "i:{i};");
                serialize_value(item, out, depth + 1)?;
            }
            out.push('}');
        }
        Value::Object(map) => {
            php_object(map)?;
            let _ = write!(out, "a:{}:{{", map.len());
            for (key, item) in map {
                match php_int_key(key) {
                    Some(i) => {
                        let _ = write!(out, "i:{i};");
                    }
                    None => out.push_str(&php_serialize_string(key)),
                }
                serialize_value(item, out, depth + 1)?;
            }
            out.push('}');
        }
    }
    Ok(())
}

/// PHP turns a string key that is a canonical decimal integer into an integer key.
fn php_int_key(key: &str) -> Option<i64> {
    let i: i64 = key.parse().ok()?;
    (i.to_string() == key).then_some(i)
}

/// `serialize()` of a float (`serialize_precision = -1`): the fewest digits that read back the
/// same, without `.0` for whole numbers.
fn php_float(f: f64) -> String {
    if f.is_nan() {
        return "NAN".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "INF".into() } else { "-INF".into() };
    }
    let text = format!("{f}");
    text.strip_suffix(".0").map_or(text.clone(), str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unserialize::unserialize;
    use serde_json::json;

    #[test]
    fn json_like_php() {
        let value = json!({
            "a/b": "Мария \"q\" \\ \n\t\u{1}\u{7f} 😀",
            "list": {"0": "x", "1": "y"},
            "map": {"1": "x"},
            "empty": {},
            "n": [1, -2, 1.5, 1.0, true, null],
        });
        assert_eq!(
            php_json_encode(&value).unwrap(),
            "{\"a\\/b\":\"\\u041c\\u0430\\u0440\\u0438\\u044f \\\"q\\\" \\\\ \\n\\t\\u0001\u{7f} \\ud83d\\ude00\",\"list\":[\"x\",\"y\"],\"map\":{\"1\":\"x\"},\"empty\":[],\"n\":[1,-2,1.5,1,true,null]}"
        );
    }

    #[test]
    fn serialize_like_php_and_reads_back() {
        let value = json!({"_token": "t", "5": "five", "05": "str", "nested": {"a": [true, null, 2.5, 3.0]}, "ü": "Мария"});
        let text = php_serialize(&value).unwrap();
        assert_eq!(
            text,
            r#"a:5:{s:6:"_token";s:1:"t";i:5;s:4:"five";s:2:"05";s:3:"str";s:6:"nested";a:1:{s:1:"a";a:4:{i:0;b:1;i:1;N;i:2;d:2.5;i:3;d:3;}}s:2:"ü";s:10:"Мария";}"#
        );
        assert_eq!(unserialize(text.as_bytes()).unwrap(), value);
    }

    #[test]
    fn json_flags_like_php() {
        let value = json!({"s": "a/b <i>&'\"\u{e9}\u{2028}"});
        let all = JsonOptions {
            unescaped_slashes: true,
            unescaped_unicode: true,
            ..JsonOptions::BLADE
        };
        assert_eq!(
            php_json_encode_with(&value, all).unwrap(),
            "{\"s\":\"a/b \\u003Ci\\u003E\\u0026\\u0027\\u0022\u{e9}\\u2028\"}"
        );
    }

    #[test]
    fn refuses_php_objects() {
        let bag = json!({"errors": {"__class": "Illuminate\\Support\\ViewErrorBag", "bags": []}});
        assert!(php_json_encode(&bag).is_err());
        assert!(php_serialize(&bag).is_err());
    }
}
