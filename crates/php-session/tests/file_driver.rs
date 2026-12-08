//! The whole path for the `file` driver: a session file as PHP wrote it, loaded by id.
#![cfg(feature = "file")]

use laravel_core::crypt::{Cipher, Encrypter};
use owlfold_laravel_php_session::{Driver, PhpSession, PhpSessionConfig, UserId};
use serde_json::Value;

#[tokio::test]
async fn loads_a_session_file_php_wrote() {
    let f: Value = serde_json::from_str(include_str!("fixtures/laravel.json")).unwrap();
    let id = f["session_id"].as_str().unwrap();
    let encrypter =
        Encrypter::new(f["cbc_key"].as_str().unwrap().as_bytes(), Cipher::Aes256Cbc).unwrap();

    let folder = std::env::temp_dir().join(format!("owlfold-php-session-{}", std::process::id()));
    tokio::fs::create_dir_all(&folder).await.unwrap();
    tokio::fs::write(folder.join(id), f["data_php"].as_str().unwrap())
        .await
        .unwrap();
    let config = PhpSessionConfig::new(Driver::file(&folder));

    let session = PhpSession::load(id, &config, &encrypter)
        .await
        .unwrap()
        .expect("the session");
    assert_eq!(session.user_id(), Some(UserId::Int(42)));

    // Older than the lifetime: PHP would not read it.
    let expired = config.clone().lifetime_minutes(0);
    assert!(
        PhpSession::load(id, &expired, &encrypter)
            .await
            .unwrap()
            .is_none()
    );
    // An id PHP would not accept never touches the disk.
    assert!(
        PhpSession::load("../../etc/passwd", &config, &encrypter)
            .await
            .unwrap()
            .is_none()
    );
    // No such session.
    assert!(
        PhpSession::load(&"a".repeat(40), &config, &encrypter)
            .await
            .unwrap()
            .is_none()
    );

    tokio::fs::remove_dir_all(&folder).await.unwrap();
}

/// A Laravel Rust request with this application key, a cookie header, and a user agent.
fn request(encrypter: &Encrypter, cookie: Option<&str>) -> laravel::http::Request {
    use laravel::axum::body::Body;
    let mut builder = laravel::axum::http::Request::builder()
        .uri("http://localhost/en/quizzes")
        .header("user-agent", "Mozilla/5.0 (file driver test)");
    if let Some(cookie) = cookie {
        builder = builder.header("cookie", cookie);
    }
    let mut http = builder.body(Body::empty()).unwrap();
    http.extensions_mut()
        .insert(Ok::<Encrypter, laravel_core::crypt::KeyError>(
            encrypter.clone(),
        ));
    laravel::http::Request::from_http(http)
}

#[tokio::test]
#[allow(clippy::too_many_lines)] // one visitor's story, step by step
async fn starts_saves_and_refreshes_a_guest_session() {
    use owlfold_laravel_php_session::{Serialization, Started};

    let encrypter = Encrypter::new(
        Encrypter::generate_key(Cipher::Aes256Cbc).as_bytes(),
        Cipher::Aes256Cbc,
    )
    .unwrap();
    let folder =
        std::env::temp_dir().join(format!("owlfold-php-session-write-{}", std::process::id()));
    tokio::fs::create_dir_all(&folder).await.unwrap();
    let config = PhpSessionConfig::new(Driver::file(&folder))
        .cookie("devsense-session")
        .serialization(Serialization::Json);

    // No cookie: a new session, stored on save.
    let Started::New(mut session) = PhpSession::start(&request(&encrypter, None), &config)
        .await
        .unwrap()
    else {
        panic!("a request without a cookie starts a new session");
    };
    session.set_previous("http://localhost/en/quizzes", Some("quizzes.index"));
    assert!(
        session
            .save(&request(&encrypter, None), &config)
            .await
            .unwrap()
    );
    let stored = tokio::fs::read_to_string(folder.join(session.id()))
        .await
        .unwrap();
    assert_eq!(
        stored,
        format!(
            r#"{{"_token":"{}","_previous":{{"url":"http:\/\/localhost\/en\/quizzes","route":"quizzes.index"}},"_flash":{{"old":[],"new":[]}}}}"#,
            session.token().unwrap()
        )
    );

    // The browser sends the cookie back: the same session, the same token.
    let headers = session
        .cookie_headers(&config, &encrypter, false, 0)
        .unwrap();
    let value = headers[1].split(';').next().unwrap().to_owned();
    let value = value
        .replace("%3D", "=")
        .replace("%2B", "+")
        .replace("%2F", "/");
    let Started::Stored(mut again) = PhpSession::start(&request(&encrypter, Some(&value)), &config)
        .await
        .unwrap()
    else {
        panic!("the cookie leads to the stored session");
    };
    assert_eq!((again.id(), again.token()), (session.id(), session.token()));
    again.set_previous("http://localhost/en/quizzes/php", Some("quizzes.show"));
    assert!(
        again
            .save(&request(&encrypter, Some(&value)), &config)
            .await
            .unwrap()
    );

    // Changed by someone else since it was loaded: not written.
    let mut stale = PhpSession::load(again.id(), &config, &encrypter)
        .await
        .unwrap()
        .unwrap();
    tokio::fs::write(folder.join(again.id()), r#"{"_token":"changed"}"#)
        .await
        .unwrap();
    assert!(
        !stale
            .save(&request(&encrypter, Some(&value)), &config)
            .await
            .unwrap()
    );
    assert_eq!(
        tokio::fs::read_to_string(folder.join(again.id()))
            .await
            .unwrap(),
        r#"{"_token":"changed"}"#
    );

    // A cookie made with another key, or for no stored session: left to PHP.
    let other = Encrypter::new(
        Encrypter::generate_key(Cipher::Aes256Cbc).as_bytes(),
        Cipher::Aes256Cbc,
    )
    .unwrap();
    assert_eq!(
        PhpSession::start(&request(&other, Some(&value)), &config)
            .await
            .unwrap(),
        Started::Unusable
    );
    tokio::fs::remove_file(folder.join(again.id()))
        .await
        .unwrap();
    assert_eq!(
        PhpSession::start(&request(&encrypter, Some(&value)), &config)
            .await
            .unwrap(),
        Started::Unusable
    );

    // A new session never overwrites a file that is already there.
    let mut clash = PhpSession::fresh(&config).unwrap();
    tokio::fs::write(folder.join(clash.id()), "{}")
        .await
        .unwrap();
    assert!(
        clash
            .save(&request(&encrypter, None), &config)
            .await
            .is_err()
    );

    tokio::fs::remove_dir_all(&folder).await.unwrap();
}
