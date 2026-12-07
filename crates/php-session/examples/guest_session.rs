//! Start a guest session as a Rust page would, and print what PHP gets: the `Set-Cookie` headers
//! and the stored session data, with the throwaway key that encrypted them. Feed it to
//! tests/fixtures/accept.php to have PHP Laravel itself read it back:
//!
//! ```console
//! $ cargo run --example guest_session | php tests/fixtures/accept.php /path/to/laravel-app/vendor/autoload.php
//! ```

use laravel_core::crypt::{Cipher, Encrypter};
use owlfold_laravel_php_session::{Driver, PhpSession, PhpSessionConfig, Serialization};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let key = Encrypter::generate_key(Cipher::Aes256Cbc);
    let encrypter = Encrypter::new(key.as_bytes(), Cipher::Aes256Cbc)?;
    let config = PhpSessionConfig::new(Driver::database())
        .cookie("devsense-session")
        .serialization(Serialization::Json);

    let mut session = PhpSession::fresh(&config)?;
    session.set_previous("https://example.com/en/quizzes", Some("quizzes.index"));
    session.age_flash_data();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs();
    let now = i64::try_from(now)?;
    let headers = session.cookie_headers(&config, &encrypter, true, now)?;

    let out = serde_json::json!({
        "note": "A throwaway key made for this run; not a secret of any environment.",
        "key": key.as_str(),
        "cookie_name": config.cookie_name(),
        "id": session.id(),
        "token": session.token(),
        "now": now,
        "lifetime": config.lifetime().as_secs(),
        "set_cookie": headers,
        "data": session.encode_data(&config, &encrypter)?,
    });
    println!("{out}");
    Ok(())
}
