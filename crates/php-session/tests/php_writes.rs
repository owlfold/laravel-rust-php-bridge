//! What this crate writes, against what PHP Laravel writes: tests/fixtures/writing.json, made by
//! make-writing.php with Laravel's and Symfony's own classes. And sessions this crate starts, read
//! back the way PHP reads them (the cookie, the stored data).

use laravel_core::crypt::{Cipher, Encrypter};
use owlfold_laravel_php_session::config::{
    CookieEncryption, CookieOptions, Driver, PhpSessionConfig, Serialization,
};
use owlfold_laravel_php_session::cookie::{decrypt_cookie, session_id};
use owlfold_laravel_php_session::serialize::{php_json_encode, php_serialize};
use owlfold_laravel_php_session::session::{
    decode_cache_value, decode_data, decode_database_payload, encode_cache_value,
    encode_database_payload,
};
use owlfold_laravel_php_session::set_cookie::SetCookie;
use owlfold_laravel_php_session::unserialize::unserialize;
use owlfold_laravel_php_session::{PhpSession, is_valid_id};
use serde_json::{Value, json};

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/writing.json")).expect("the fixture is JSON")
}

fn s<'a>(f: &'a Value, key: &str) -> &'a str {
    f[key]
        .as_str()
        .unwrap_or_else(|| panic!("fixture field {key}"))
}

fn encrypter() -> Encrypter {
    Encrypter::new(
        Encrypter::generate_key(Cipher::Aes256Cbc).as_bytes(),
        Cipher::Aes256Cbc,
    )
    .unwrap()
}

fn json_config() -> PhpSessionConfig {
    PhpSessionConfig::new(Driver::database()).serialization(Serialization::Json)
}

#[test]
fn writes_session_data_as_php() {
    let f = fixture();
    // The attributes went through PHP's JSON into the fixture, keys in PHP's order.
    assert_eq!(
        php_json_encode(&f["attributes"]).unwrap(),
        s(&f, "data_json")
    );
    // serialize() keeps floats PHP's JSON shows as integers: read PHP's own string back.
    let from_php = unserialize(s(&f, "data_php").as_bytes()).unwrap();
    assert_eq!(php_serialize(&from_php).unwrap(), s(&f, "data_php"));
    assert_eq!(php_json_encode(&from_php).unwrap(), s(&f, "data_json"));

    assert_eq!(
        encode_database_payload(s(&f, "data_json")),
        s(&f, "database_json")
    );
    assert_eq!(
        encode_cache_value(s(&f, "data_json"), true),
        s(&f, "redis_json")
    );
}

#[test]
fn writes_set_cookie_as_symfony() {
    let f = fixture();
    let now = f["now"].as_i64().unwrap();
    let expires = f["expires"].as_i64().unwrap();
    let value = s(&f, "cookie_value");
    let cookies = &f["cookies"];
    let session = SetCookie {
        name: "laravel_session",
        value,
        expires,
        path: "/",
        domain: None,
        secure: false,
        http_only: true,
        same_site: Some("lax"),
        partitioned: false,
    };
    assert_eq!(session.header(now), s(cookies, "session"));
    let https = SetCookie {
        secure: true,
        ..session.clone()
    };
    assert_eq!(https.header(now), s(cookies, "session_https"));
    let xsrf = SetCookie {
        name: "XSRF-TOKEN",
        http_only: false,
        ..session.clone()
    };
    assert_eq!(xsrf.header(now), s(cookies, "xsrf"));
    let no_same_site = SetCookie {
        same_site: None,
        ..xsrf.clone()
    };
    assert_eq!(no_same_site.header(now), s(cookies, "no_same_site"));
    let everything = SetCookie {
        name: "laravel_session",
        value,
        expires: 0,
        path: "/app",
        domain: Some(".example.com"),
        secure: true,
        http_only: true,
        same_site: Some("strict"),
        partitioned: true,
    };
    assert_eq!(everything.header(now), s(cookies, "everything"));
}

/// The value of a `Set-Cookie` header, URL-decoded as a browser sends it back... as PHP reads it.
fn cookie_value(header: &str) -> String {
    let raw = header.split(';').next().unwrap().split_once('=').unwrap().1;
    let mut bytes = Vec::new();
    let mut input = raw.bytes();
    while let Some(b) = input.next() {
        if b == b'%' {
            let hex: String = [input.next().unwrap(), input.next().unwrap()]
                .iter()
                .map(|b| char::from(*b))
                .collect();
            bytes.push(u8::from_str_radix(&hex, 16).unwrap());
        } else {
            bytes.push(b);
        }
    }
    String::from_utf8(bytes).unwrap()
}

#[test]
fn a_fresh_session_as_php_starts_one() {
    let config = json_config();
    let session = PhpSession::fresh(&config).unwrap();
    assert!(is_valid_id(session.id()));
    assert!(!session.is_stored());
    let token = session.token().unwrap();
    assert_eq!(token.len(), 40);
    assert!(token.bytes().all(|b| b.is_ascii_alphanumeric()));
    assert_ne!(token, session.id());
    // Two sessions never share an id or a token.
    let other = PhpSession::fresh(&config).unwrap();
    assert_ne!(other.id(), session.id());
    assert_ne!(other.token(), session.token());
}

#[test]
fn a_guest_session_after_a_page_as_php_stores_it() {
    let config = json_config();
    let mut session = PhpSession::fresh(&config).unwrap();
    session.set_previous("http://localhost:8098/en/quizzes", Some("quizzes.index"));
    session.age_flash_data();
    let data = session.encode_data(&config, &encrypter()).unwrap();
    // What PHP stored for a guest's first visit to the same page (Laravel 13.45).
    let php = format!(
        r#"{{"_token":"{}","_previous":{{"url":"http:\/\/localhost:8098\/en\/quizzes","route":"quizzes.index"}},"_flash":{{"old":[],"new":[]}}}}"#,
        session.token().unwrap()
    );
    assert_eq!(data, php);
    assert!(!session.has_flash_data());
}

#[test]
fn ages_flash_data_as_php() {
    let config = json_config();
    let attributes = json!({
        "_token": "t",
        "status": "saved",
        "errors": {"default": "x"},
        "nested": {"a": 1, "b": 2},
        "_flash": {"old": ["status", "nested.a"], "new": ["kept"]},
        "kept": "yes",
    });
    let mut session = PhpSession::new(
        "a".repeat(40),
        attributes.as_object().unwrap().clone(),
        &config,
    );
    assert!(session.has_flash_data());
    session.age_flash_data();
    assert_eq!(
        Value::Object(session.all().clone()),
        json!({
            "_token": "t",
            "errors": {"default": "x"},
            "nested": {"b": 2},
            "_flash": {"old": ["kept"], "new": []},
            "kept": "yes",
        })
    );
    session.age_flash_data();
    assert!(session.get("kept").is_none());
    assert!(!session.has_flash_data());
}

#[test]
fn rust_cookies_read_back_as_php_reads_them() {
    let encrypter = encrypter();
    let config = json_config().cookie("devsense-session");
    let session = PhpSession::fresh(&config).unwrap();
    let headers = session
        .cookie_headers(&config, &encrypter, true, 1_796_677_905)
        .unwrap();
    assert_eq!(headers.len(), 2);
    let (xsrf, cookie) = (&headers[0], &headers[1]);
    assert!(xsrf.starts_with("XSRF-TOKEN=eyJ"));
    assert!(xsrf.ends_with(
        "; expires=Mon, 07 Dec 2026 23:11:45 GMT; Max-Age=7200; path=/; secure; samesite=lax"
    ));
    assert!(cookie.starts_with("devsense-session=eyJ"));
    assert!(cookie.ends_with(
        "; expires=Mon, 07 Dec 2026 23:11:45 GMT; Max-Age=7200; path=/; secure; httponly; samesite=lax"
    ));

    // EncryptCookies: decrypt, then the name's prefix; the session id and the token come back.
    assert_eq!(
        session_id(&cookie_value(cookie), &config, &encrypter).as_deref(),
        Some(session.id())
    );
    assert_eq!(
        decrypt_cookie("XSRF-TOKEN", &cookie_value(xsrf), &encrypter).as_deref(),
        session.token()
    );
    // Each cookie only under its own name.
    assert_eq!(
        decrypt_cookie("devsense-session", &cookie_value(xsrf), &encrypter),
        None
    );

    // An HTTP request without `session.secure`: no `secure`; the setting wins over the request.
    let plain = session
        .cookie_headers(&config, &encrypter, false, 0)
        .unwrap();
    assert!(plain.iter().all(|h| !h.contains("; secure")));
    let forced = config.clone().cookie_options(CookieOptions {
        secure: Some(true),
        expire_on_close: true,
        xsrf_cookie: false,
        domain: Some(".example.com".into()),
        ..CookieOptions::default()
    });
    let headers = session
        .cookie_headers(&forced, &encrypter, false, 0)
        .unwrap();
    assert_eq!(headers.len(), 1);
    assert!(headers[0].ends_with("; path=/; domain=.example.com; secure; httponly; samesite=lax"));
    assert!(!headers[0].contains("expires="));

    // A cookie PHP does not encrypt holds the id as it is.
    let raw = config.cookie_encryption(CookieEncryption::None);
    let headers = session.cookie_headers(&raw, &encrypter, false, 0).unwrap();
    assert!(headers[1].starts_with(&format!("devsense-session={};", session.id())));
}

#[test]
fn rust_data_reads_back_in_every_format() {
    let encrypter = encrypter();
    let mut session = PhpSession::fresh(&json_config()).unwrap();
    session.put("pending_quiz", json!({"slug": "php", "answers": {"12": 1}}));
    session.set_previous("https://example.com/en/quizzes/php", Some("quizzes.show"));
    session.age_flash_data();
    for config in [
        json_config(),
        PhpSessionConfig::new(Driver::database()),
        json_config().encrypt(true),
        PhpSessionConfig::new(Driver::database()).encrypt(true),
    ] {
        let data = session.encode_data(&config, &encrypter).unwrap();
        let payload = encode_database_payload(&data);
        let read = decode_data(
            &decode_database_payload(&payload).unwrap(),
            &config,
            &encrypter,
        );
        assert_eq!(read.as_ref(), Some(session.all()), "{config:?}");
        let cached = decode_cache_value(encode_cache_value(&data, true).as_bytes(), true).unwrap();
        assert_eq!(cached, data.as_bytes());
    }
}

#[test]
fn refuses_a_session_without_token_for_xsrf() {
    let config = json_config();
    let session = PhpSession::new("a".repeat(40), serde_json::Map::new(), &config);
    assert!(
        session
            .cookie_headers(&config, &encrypter(), false, 0)
            .is_err()
    );
}
