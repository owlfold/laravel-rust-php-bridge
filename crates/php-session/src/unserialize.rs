//! PHP's `serialize()` format, read into [`serde_json::Value`].
//!
//! PHP Laravel stores a session with `serialize()` unless `config/session.php` sets
//! `'serialization' => 'json'`, and Laravel's cache (the `redis` session driver) serializes every
//! value it stores. This reader turns such a string into JSON the way PHP's `json_encode()` would see
//! the same data, so a session reads the same whichever serialization PHP uses:
//!
//! - an array with the keys `0, 1, 2, …` in that order becomes a JSON array; any other array
//!   becomes a JSON object with string keys;
//! - an object becomes a JSON object with its class under `"__class"` and its properties, without
//!   PHP's visibility markers. **No PHP class is ever instantiated**: the data stays data;
//! - an object with custom serialization (`C:`) keeps its raw data under `"__serialized"`;
//! - an enum case (`E:`) becomes `{"__enum": "Class:Case"}`;
//! - a reference (`r:` / `R:`) becomes `null`: Laravel's session data does not use them;
//! - `INF`, `-INF` and `NAN` become `null`, as in `json_encode()`;
//! - strings that are not valid UTF-8 are read with replacement characters.
//!
//! Input is bounded: nesting deeper than [`MAX_DEPTH`] and lengths beyond the input are errors.

use serde_json::{Map, Number, Value};

/// The deepest nesting of arrays and objects accepted.
pub const MAX_DEPTH: usize = 64;

/// Why a string is not PHP's serialize format.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnserializeError {
    /// Byte offset where reading stopped.
    pub offset: usize,
    /// What was expected there.
    pub message: &'static str,
}

impl std::fmt::Display for UnserializeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "not PHP serialize() data at byte {}: {}",
            self.offset, self.message
        )
    }
}

impl std::error::Error for UnserializeError {}

/// Read one value written by PHP's `serialize()`. The whole input must be that one value.
///
/// ```
/// use owlfold_laravel_php_session::unserialize::unserialize;
/// use serde_json::json;
///
/// let value = unserialize(br#"a:2:{s:6:"_token";s:3:"abc";s:5:"items";a:2:{i:0;i:7;i:1;i:8;}}"#)?;
/// assert_eq!(value, json!({"_token": "abc", "items": [7, 8]}));
/// # Ok::<(), owlfold_laravel_php_session::unserialize::UnserializeError>(())
/// ```
///
/// # Errors
///
/// Fails when the input is not exactly one value in PHP's serialize format.
pub fn unserialize(input: &[u8]) -> Result<Value, UnserializeError> {
    let mut reader = Reader { input, pos: 0 };
    let value = reader.value(0)?;
    if reader.pos != input.len() {
        return Err(reader.error("trailing data after the value"));
    }
    Ok(value)
}

/// Read a PHP-serialized string (`s:N:"…";`) and return its contents, as Laravel's encrypter and
/// cache store strings. `None` for any other value.
pub fn unserialize_string(input: &[u8]) -> Option<String> {
    match unserialize(input).ok()? {
        Value::String(s) => Some(s),
        _ => None,
    }
}

struct Reader<'a> {
    input: &'a [u8],
    pos: usize,
}

impl Reader<'_> {
    fn error(&self, message: &'static str) -> UnserializeError {
        UnserializeError {
            offset: self.pos,
            message,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.input.get(self.pos).copied()
    }

    fn expect(&mut self, byte: u8, message: &'static str) -> Result<(), UnserializeError> {
        if self.peek() == Some(byte) {
            self.pos += 1;
            Ok(())
        } else {
            Err(self.error(message))
        }
    }

    /// The bytes up to (not including) `end`, which is consumed.
    fn until(&mut self, end: u8) -> Result<&[u8], UnserializeError> {
        let start = self.pos;
        let len = self.input[start..]
            .iter()
            .position(|&b| b == end)
            .ok_or_else(|| self.error("unterminated token"))?;
        self.pos = start + len + 1;
        Ok(&self.input[start..start + len])
    }

    fn integer(&mut self, end: u8) -> Result<i64, UnserializeError> {
        let at = self.pos;
        let digits = self.until(end)?;
        std::str::from_utf8(digits)
            .ok()
            .and_then(|s| s.parse::<i64>().ok())
            .ok_or(UnserializeError {
                offset: at,
                message: "expected an integer",
            })
    }

    fn length(&mut self, end: u8) -> Result<usize, UnserializeError> {
        let at = self.pos;
        usize::try_from(self.integer(end)?).map_err(|_| UnserializeError {
            offset: at,
            message: "expected a length",
        })
    }

    /// `N:"…"` after the type letter and colon: a length, then that many bytes in quotes.
    fn quoted(&mut self) -> Result<Vec<u8>, UnserializeError> {
        let len = self.length(b':')?;
        self.expect(b'"', "expected an opening quote")?;
        let end = self
            .pos
            .checked_add(len)
            .filter(|end| *end <= self.input.len())
            .ok_or_else(|| self.error("length beyond the end of the input"))?;
        let bytes = self.input[self.pos..end].to_vec();
        self.pos = end;
        self.expect(b'"', "expected a closing quote")?;
        Ok(bytes)
    }

    fn value(&mut self, depth: usize) -> Result<Value, UnserializeError> {
        if depth > MAX_DEPTH {
            return Err(self.error("nested too deeply"));
        }
        let kind = self
            .peek()
            .ok_or_else(|| self.error("unexpected end of input"))?;
        self.pos += 1;
        match kind {
            b'N' => {
                self.expect(b';', "expected ';' after N")?;
                Ok(Value::Null)
            }
            b'b' => {
                self.expect(b':', "expected ':'")?;
                match self.integer(b';')? {
                    0 => Ok(Value::Bool(false)),
                    1 => Ok(Value::Bool(true)),
                    _ => Err(self.error("a boolean is 0 or 1")),
                }
            }
            b'i' => {
                self.expect(b':', "expected ':'")?;
                Ok(Value::Number(self.integer(b';')?.into()))
            }
            b'd' => {
                self.expect(b':', "expected ':'")?;
                let at = self.pos;
                let text = self.until(b';')?;
                let number = std::str::from_utf8(text)
                    .ok()
                    .and_then(|s| s.parse::<f64>().ok())
                    .ok_or(UnserializeError {
                        offset: at,
                        message: "expected a float",
                    })?;
                Ok(Number::from_f64(number).map_or(Value::Null, Value::Number))
            }
            b's' => {
                self.expect(b':', "expected ':'")?;
                let bytes = self.quoted()?;
                self.expect(b';', "expected ';' after a string")?;
                Ok(Value::String(String::from_utf8_lossy(&bytes).into_owned()))
            }
            b'a' => {
                self.expect(b':', "expected ':'")?;
                let count = self.length(b':')?;
                self.expect(b'{', "expected '{'")?;
                let value = self.entries(count, depth, None)?;
                self.expect(b'}', "expected '}'")?;
                Ok(value)
            }
            b'O' => {
                self.expect(b':', "expected ':'")?;
                let class = String::from_utf8_lossy(&self.quoted()?).into_owned();
                self.expect(b':', "expected ':'")?;
                let count = self.length(b':')?;
                self.expect(b'{', "expected '{'")?;
                let value = self.entries(count, depth, Some(class))?;
                self.expect(b'}', "expected '}'")?;
                Ok(value)
            }
            b'C' => {
                self.expect(b':', "expected ':'")?;
                let class = String::from_utf8_lossy(&self.quoted()?).into_owned();
                self.expect(b':', "expected ':'")?;
                let len = self.length(b':')?;
                self.expect(b'{', "expected '{'")?;
                let end = self
                    .pos
                    .checked_add(len)
                    .filter(|end| *end <= self.input.len())
                    .ok_or_else(|| self.error("length beyond the end of the input"))?;
                let data = String::from_utf8_lossy(&self.input[self.pos..end]).into_owned();
                self.pos = end;
                self.expect(b'}', "expected '}'")?;
                let mut map = Map::new();
                map.insert("__class".into(), Value::String(class));
                map.insert("__serialized".into(), Value::String(data));
                Ok(Value::Object(map))
            }
            b'E' => {
                self.expect(b':', "expected ':'")?;
                let case = String::from_utf8_lossy(&self.quoted()?).into_owned();
                self.expect(b';', "expected ';' after an enum")?;
                let mut map = Map::new();
                map.insert("__enum".into(), Value::String(case));
                Ok(Value::Object(map))
            }
            b'r' | b'R' => {
                self.expect(b':', "expected ':'")?;
                self.integer(b';')?;
                Ok(Value::Null)
            }
            _ => {
                self.pos -= 1;
                Err(self.error("unknown type"))
            }
        }
    }

    /// `count` key/value pairs of an array, or the properties of an object of `class`.
    fn entries(
        &mut self,
        count: usize,
        depth: usize,
        class: Option<String>,
    ) -> Result<Value, UnserializeError> {
        // Each pair takes at least 6 bytes (`i:0;N;`), so a much larger count cannot be true.
        if count > self.input.len().saturating_sub(self.pos) / 4 + 1 {
            return Err(self.error("more entries than the input can hold"));
        }
        let mut pairs: Vec<(Value, Value)> = Vec::with_capacity(count);
        for _ in 0..count {
            let key @ (Value::Number(_) | Value::String(_)) = self.value(depth + 1)? else {
                return Err(self.error("an array key is an integer or a string"));
            };
            let value = self.value(depth + 1)?;
            pairs.push((key, value));
        }

        let sequential = class.is_none()
            && pairs
                .iter()
                .enumerate()
                .all(|(i, (key, _))| key.as_u64() == u64::try_from(i).ok());
        if sequential && !pairs.is_empty() {
            return Ok(Value::Array(pairs.into_iter().map(|(_, v)| v).collect()));
        }

        let mut map = Map::new();
        if let Some(class) = class {
            map.insert("__class".into(), Value::String(class));
        }
        for (key, value) in pairs {
            let key = match key {
                Value::String(s) => property_name(&s),
                other => other.to_string(),
            };
            map.insert(key, value);
        }
        // `json_encode([])` is `[]`: an empty PHP array reads as an empty JSON array.
        if map.is_empty() {
            return Ok(Value::Array(Vec::new()));
        }
        Ok(Value::Object(map))
    }
}

/// A property name without PHP's visibility marker: `"\0*\0name"` (protected) and
/// `"\0Class\0name"` (private) are both `name`.
fn property_name(name: &str) -> String {
    match name.strip_prefix('\0') {
        Some(rest) => rest
            .split_once('\0')
            .map_or(rest, |(_, name)| name)
            .to_owned(),
        None => name.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn read(s: &str) -> Value {
        unserialize(s.as_bytes()).unwrap()
    }

    #[test]
    fn scalars() {
        assert_eq!(read("N;"), Value::Null);
        assert_eq!(read("b:1;"), json!(true));
        assert_eq!(read("b:0;"), json!(false));
        assert_eq!(read("i:-42;"), json!(-42));
        assert_eq!(read("d:1.5;"), json!(1.5));
        assert_eq!(read("d:INF;"), Value::Null);
        assert_eq!(read("d:NAN;"), Value::Null);
        assert_eq!(read(r#"s:6:"héllo";"#), json!("héllo"));
    }

    #[test]
    fn string_lengths_are_bytes_and_may_hold_quotes() {
        assert_eq!(read(r#"s:3:"a"b";"#), json!("a\"b"));
        assert_eq!(read(r#"s:2:"я";"#), json!("я"));
    }

    #[test]
    fn arrays_like_json_encode() {
        assert_eq!(
            read("a:2:{i:0;s:1:\"a\";i:1;s:1:\"b\";}"),
            json!(["a", "b"])
        );
        assert_eq!(
            read("a:2:{i:1;s:1:\"a\";i:2;s:1:\"b\";}"),
            json!({"1": "a", "2": "b"})
        );
        assert_eq!(read("a:1:{s:1:\"k\";i:7;}"), json!({"k": 7}));
        assert_eq!(read("a:0:{}"), json!([]));
    }

    #[test]
    fn objects_are_data_with_their_class() {
        let s = "O:8:\"stdClass\":3:{s:1:\"a\";i:1;s:4:\"\0*\0b\";i:2;s:11:\"\0Foo\0secret\";i:3;}";
        assert_eq!(
            read(s),
            json!({"__class": "stdClass", "a": 1, "b": 2, "secret": 3})
        );
        assert_eq!(
            read("C:3:\"Foo\":5:{hello}"),
            json!({"__class": "Foo", "__serialized": "hello"})
        );
        assert_eq!(
            read("E:13:\"Status:Active\";"),
            json!({"__enum": "Status:Active"})
        );
    }

    #[test]
    fn references_are_null() {
        assert_eq!(read("a:2:{i:0;i:5;i:1;R:2;}"), json!([5, null]));
    }

    #[test]
    fn rejects_broken_input() {
        for bad in [
            "",
            "x",
            "i:;",
            "i:12",
            "s:10:\"short\";",
            "s:5:\"hello\"",
            "a:1:{i:0;}",
            "a:99999999:{}",
            "b:2;",
            "N;N;",
            "a:1:{a:0:{}i:1;}",
        ] {
            assert!(unserialize(bad.as_bytes()).is_err(), "{bad:?} should fail");
        }
    }

    #[test]
    fn limits_nesting() {
        let deep = "a:1:{i:0;".repeat(MAX_DEPTH + 2) + "N;" + &"}".repeat(MAX_DEPTH + 2);
        assert!(unserialize(deep.as_bytes()).is_err());
        let ok = "a:1:{i:0;".repeat(10) + "N;" + &"}".repeat(10);
        assert!(unserialize(ok.as_bytes()).is_ok());
    }

    #[test]
    fn reads_serialized_strings() {
        assert_eq!(unserialize_string(br#"s:3:"abc";"#).as_deref(), Some("abc"));
        assert_eq!(unserialize_string(b"i:3;"), None);
    }
}
