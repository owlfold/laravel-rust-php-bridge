//! Against what PHP Laravel really writes: tests/fixtures/laravel.json, made by make.php with
//! Laravel's own classes and throwaway keys.

use laravel_core::crypt::{Cipher, Encrypter};
use owlfold_laravel_php_session::config::{
    CookieEncryption, Driver, PhpSessionConfig, Serialization,
};
use owlfold_laravel_php_session::cookie::{decrypt_cookie, session_id};
use owlfold_laravel_php_session::session::{
    decode_cache_value, decode_data, decode_database_payload,
};
use owlfold_laravel_php_session::{PhpSession, Recaller, UserId, recaller_name};
use serde_json::{Map, Value};

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/laravel.json")).expect("the fixture is JSON")
}

fn s<'a>(f: &'a Value, key: &str) -> &'a str {
    f[key]
        .as_str()
        .unwrap_or_else(|| panic!("fixture field {key}"))
}

fn cbc(f: &Value) -> Encrypter {
    Encrypter::new(s(f, "cbc_key").as_bytes(), Cipher::Aes256Cbc).unwrap()
}

fn config() -> PhpSessionConfig {
    PhpSessionConfig::new(Driver::database())
}

fn attributes(f: &Value) -> Map<String, Value> {
    f["attributes"].as_object().unwrap().clone()
}

#[test]
fn reads_the_session_cookie_with_either_cipher() {
    let f = fixture();
    let name = s(&f, "cookie_name");
    assert_eq!(
        decrypt_cookie(name, s(&f, "cookie_cbc"), &cbc(&f)).as_deref(),
        Some(s(&f, "session_id"))
    );

    let gcm = Encrypter::new(s(&f, "gcm_key").as_bytes(), Cipher::Aes256Gcm).unwrap();
    assert_eq!(
        decrypt_cookie(name, s(&f, "cookie_gcm"), &gcm).as_deref(),
        Some(s(&f, "session_id"))
    );
}

#[test]
fn refuses_a_cookie_under_another_name_or_key() {
    let f = fixture();
    assert_eq!(
        decrypt_cookie("XSRF-TOKEN", s(&f, "cookie_cbc"), &cbc(&f)),
        None
    );
    let other = Encrypter::new(
        Encrypter::generate_key(Cipher::Aes256Cbc).as_bytes(),
        Cipher::Aes256Cbc,
    )
    .unwrap();
    assert_eq!(
        decrypt_cookie(s(&f, "cookie_name"), s(&f, "cookie_cbc"), &other),
        None
    );
}

#[test]
fn reads_the_session_id_as_configured() {
    let f = fixture();
    let id = s(&f, "session_id");
    assert_eq!(
        session_id(s(&f, "cookie_cbc"), &config(), &cbc(&f)).as_deref(),
        Some(id)
    );
    // Already decrypted by Laravel Rust's EncryptCookies, or never encrypted by PHP.
    for mode in [
        CookieEncryption::DecryptedByFramework,
        CookieEncryption::None,
    ] {
        let config = config().cookie_encryption(mode);
        assert_eq!(session_id(id, &config, &cbc(&f)).as_deref(), Some(id));
        assert_eq!(session_id("not-a-session-id", &config, &cbc(&f)), None);
    }
    // A plain id where an encrypted cookie is expected is refused.
    assert_eq!(session_id(id, &config(), &cbc(&f)), None);
}

#[test]
fn reads_the_database_payload_in_both_serializations() {
    let f = fixture();
    let php = decode_database_payload(s(&f, "database_php")).unwrap();
    let mut from_php = decode_data(&php, &config(), &cbc(&f)).unwrap();
    let errors = from_php.remove("errors").expect("the errors bag");
    assert_eq!(errors["__class"], "Illuminate\\Support\\ViewErrorBag");
    assert_eq!(
        errors["bags"]["default"]["messages"]["email"][0],
        "The email field is required."
    );
    assert_eq!(from_php, attributes(&f));

    let json = decode_database_payload(s(&f, "database_json")).unwrap();
    let from_json = decode_data(
        &json,
        &config().serialization(Serialization::Json),
        &cbc(&f),
    )
    .unwrap();
    assert_eq!(from_json, attributes(&f));
}

#[test]
fn reads_the_redis_value() {
    let f = fixture();
    let data = decode_cache_value(s(&f, "redis_php").as_bytes(), true).unwrap();
    assert_eq!(data, s(&f, "data_php").as_bytes());
    let mut session = decode_data(&data, &config(), &cbc(&f)).unwrap();
    session.remove("errors");
    assert_eq!(session, attributes(&f));
}

#[test]
fn reads_encrypted_session_data() {
    let f = fixture();
    let json = config().encrypt(true).serialization(Serialization::Json);
    assert_eq!(
        decode_data(s(&f, "encrypted_json").as_bytes(), &json, &cbc(&f)),
        Some(attributes(&f))
    );

    let mut php = decode_data(
        s(&f, "encrypted_php").as_bytes(),
        &config().encrypt(true),
        &cbc(&f),
    )
    .unwrap();
    php.remove("errors");
    assert_eq!(php, attributes(&f));

    // PHP starts an empty session when the data does not decrypt; so do we.
    let wrong = Encrypter::new(s(&f, "gcm_key").as_bytes(), Cipher::Aes256Cbc).unwrap();
    assert_eq!(
        decode_data(s(&f, "encrypted_json").as_bytes(), &json, &wrong),
        None
    );
}

#[test]
fn knows_the_user_and_checks_the_password_hash() {
    let f = fixture();
    let session = PhpSession::new(s(&f, "session_id"), attributes(&f), &config());
    assert_eq!(session.user_id(), Some(UserId::Int(42)));
    assert_eq!(session.user_id_for("admin"), None);
    assert_eq!(session.token(), Some("csrf-fixture-token"));
    assert_eq!(session.previous_url(), Some("https://example.com/account"));
    assert_eq!(
        session.password_hash_matches(s(&f, "password_hash"), s(&f, "cbc_key")),
        Some(true)
    );
    assert_eq!(
        session.password_hash_matches("$2y$12$changed", s(&f, "cbc_key")),
        Some(false)
    );
}

#[test]
fn reads_the_remember_me_cookie() {
    let f = fixture();
    let name = recaller_name(
        "web",
        owlfold_laravel_php_session::config::DEFAULT_GUARD_CLASS,
    );
    assert_eq!(name, s(&f, "remember_name"));
    let value = decrypt_cookie(&name, s(&f, "remember_cookie"), &cbc(&f)).unwrap();
    let recaller = Recaller::parse(&value).unwrap();
    assert_eq!(
        (recaller.id.as_str(), recaller.token.as_str()),
        ("42", "remember-token")
    );
    assert!(owlfold_laravel_php_session::password_hash_matches(
        &recaller.password_hash,
        s(&f, "password_hash"),
        s(&f, "cbc_key"),
    ));
}
