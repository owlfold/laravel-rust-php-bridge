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
