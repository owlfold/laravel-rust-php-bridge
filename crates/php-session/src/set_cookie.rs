//! `Set-Cookie` headers written character for character as PHP Laravel sends them: Symfony's
//! `Cookie::__toString()`, after Laravel's `EncryptCookies` has encrypted the value.

/// One cookie, with the attributes Symfony writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetCookie<'a> {
    /// The cookie's name.
    pub name: &'a str,
    /// The value, as it goes into the browser (already encrypted, not yet URL-encoded).
    pub value: &'a str,
    /// Unix time the cookie expires at; `0` for a cookie that ends with the browser session.
    pub expires: i64,
    /// `path`; empty for none.
    pub path: &'a str,
    /// `domain`; `None` or empty for none.
    pub domain: Option<&'a str>,
    /// `secure`.
    pub secure: bool,
    /// `httponly`.
    pub http_only: bool,
    /// `samesite`, lower case as Symfony stores it (`lax`, `strict`, `none`); `None` for none.
    pub same_site: Option<&'a str>,
    /// `partitioned`.
    pub partitioned: bool,
}

impl SetCookie<'_> {
    /// The header value at the Unix time `now` (for `Max-Age`), as `Cookie::__toString()`
    /// writes it.
    ///
    /// ```
    /// use owlfold_laravel_php_session::set_cookie::SetCookie;
    ///
    /// let cookie = SetCookie {
    ///     name: "laravel_session",
    ///     value: "eyJpdiI6Ij=",
    ///     expires: 1_796_685_105,
    ///     path: "/",
    ///     domain: None,
    ///     secure: true,
    ///     http_only: true,
    ///     same_site: Some("lax"),
    ///     partitioned: false,
    /// };
    /// assert_eq!(
    ///     cookie.header(1_796_677_905),
    ///     "laravel_session=eyJpdiI6Ij%3D; expires=Mon, 07 Dec 2026 23:11:45 GMT; Max-Age=7200; path=/; secure; httponly; samesite=lax",
    /// );
    /// ```
    pub fn header(&self, now: i64) -> String {
        let mut out = String::new();
        for c in self.name.chars() {
            match c {
                '=' => out.push_str("%3D"),
                ',' => out.push_str("%2C"),
                ';' => out.push_str("%3B"),
                ' ' => out.push_str("%20"),
                '\t' => out.push_str("%09"),
                '\r' => out.push_str("%0D"),
                '\n' => out.push_str("%0A"),
                '\u{0B}' => out.push_str("%0B"),
                '\u{0C}' => out.push_str("%0C"),
                c => out.push(c),
            }
        }
        out.push('=');
        if self.value.is_empty() {
            out.push_str("deleted; expires=");
            out.push_str(&http_date(now - 31_536_001));
            out.push_str("; Max-Age=0");
        } else {
            out.push_str(&rawurlencode(self.value));
            if self.expires != 0 {
                out.push_str("; expires=");
                out.push_str(&http_date(self.expires));
                out.push_str("; Max-Age=");
                out.push_str(&(self.expires - now).max(0).to_string());
            }
        }
        if !self.path.is_empty() {
            out.push_str("; path=");
            out.push_str(self.path);
        }
        if let Some(domain) = self.domain.filter(|d| !d.is_empty()) {
            out.push_str("; domain=");
            out.push_str(domain);
        }
        if self.secure {
            out.push_str("; secure");
        }
        if self.http_only {
            out.push_str("; httponly");
        }
        if let Some(same_site) = self.same_site {
            out.push_str("; samesite=");
            out.push_str(same_site);
        }
        if self.partitioned {
            out.push_str("; partitioned");
        }
        out
    }
}

/// PHP's `rawurlencode()`: everything but `A-Z a-z 0-9 - _ . ~` as `%XX`.
pub fn rawurlencode(value: &str) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(value.len() + value.len() / 8);
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// `gmdate('D, d M Y H:i:s T', $time)`: `Mon, 07 Dec 2026 23:11:45 GMT`.
pub fn http_date(time: i64) -> String {
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let days = time.div_euclid(86_400);
    let seconds = time.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let weekday = DAYS[usize::try_from(days.rem_euclid(7)).unwrap_or(0)];
    let month_name = MONTHS[usize::try_from(month - 1).unwrap_or(0)];
    format!(
        "{weekday}, {day:02} {month_name} {year:04} {:02}:{:02}:{:02} GMT",
        seconds / 3600,
        seconds % 3600 / 60,
        seconds % 60
    )
}

/// Days since 1970-01-01 to (year, month 1–12, day 1–31), proleptic Gregorian (Howard Hinnant).
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_as_gmdate_writes_them() {
        assert_eq!(http_date(0), "Thu, 01 Jan 1970 00:00:00 GMT");
        assert_eq!(http_date(951_782_400), "Tue, 29 Feb 2000 00:00:00 GMT");
        assert_eq!(http_date(1_796_685_105), "Mon, 07 Dec 2026 23:11:45 GMT");
        assert_eq!(http_date(-1), "Wed, 31 Dec 1969 23:59:59 GMT");
    }

    #[test]
    fn values_as_rawurlencode_writes_them() {
        assert_eq!(rawurlencode("aZ09-_.~"), "aZ09-_.~");
        assert_eq!(rawurlencode("a+b/c=d e"), "a%2Bb%2Fc%3Dd%20e");
        assert_eq!(rawurlencode("ü"), "%C3%BC");
    }

    #[test]
    fn every_attribute_in_symfony_order() {
        let cookie = SetCookie {
            name: "a b",
            value: "v",
            expires: 0,
            path: "/app",
            domain: Some(".example.com"),
            secure: false,
            http_only: false,
            same_site: None,
            partitioned: true,
        };
        assert_eq!(
            cookie.header(100),
            "a%20b=v; path=/app; domain=.example.com; partitioned"
        );
        let past = SetCookie {
            expires: 50,
            ..cookie.clone()
        };
        assert!(past.header(100).contains("; Max-Age=0;"));
        let removed = SetCookie {
            value: "",
            ..cookie
        };
        assert!(
            removed
                .header(31_536_001)
                .starts_with("a%20b=deleted; expires=Thu, 01 Jan 1970 00:00:00 GMT; Max-Age=0;")
        );
    }
}
