//! Read — and, for guests, start and write — a PHP Laravel session from
//! [Laravel Rust](https://laravel.com/rust/docs).
//!
//! When a Laravel Rust service runs next to a PHP Laravel application on the same domain, a
//! signed-in user's browser sends both of them PHP's session cookie. This crate reads that
//! session the way PHP does, so the Rust side knows who is signed in without a second login:
//!
//! 1. the session cookie, decrypted with the shared `APP_KEY` ([`cookie`]);
//! 2. the session data from PHP's driver — `database`, `redis` or `file` ([`PhpSession::from_request`]);
//! 3. the data decrypted (`session.encrypt`) and read from PHP's `serialize()` format or JSON
//!    ([`session::decode_data`], [`unserialize`]);
//! 4. the signed-in user of a guard ([`PhpSession::user_id`]) and, for routes behind PHP's
//!    `AuthenticateSession`, the password check ([`PhpSession::password_hash_matches`]).
//!
//! Since 0.2 it also does what PHP's `StartSession` middleware does for a page a guest opens, so a
//! Rust page can carry a CSRF token PHP accepts on the next `POST`:
//!
//! 1. [`PhpSession::start`]: a new session (40 random letters and digits for the id and for
//!    `_token`, from the operating system's CSPRNG) for a visitor without a session cookie, or
//!    the visitor's stored session;
//! 2. [`PhpSession::set_previous`] (`_previous.url`, `_previous.route`);
//! 3. [`PhpSession::save`]: flash data aged, the data serialized as PHP serializes it
//!    ([`serialize`]), written to PHP's store — a new session inserted, a stored one updated only
//!    if nobody changed it meanwhile;
//! 4. [`PhpSession::cookie_headers`]: the `XSRF-TOKEN` and session `Set-Cookie` headers,
//!    encrypted as PHP's `EncryptCookies` does and written as Symfony writes them ([`set_cookie`]).
//!
//! Every setting of PHP's `config/session.php` that changes how a session is stored or sent has a
//! counterpart in [`PhpSessionConfig`], in code or in `PHP_SESSION_*` environment variables.
//!
//! Signing in and out, remember-me logins and regenerating the session id stay with PHP.
//!
//! # Example
//!
//! ```toml
//! [dependencies]
//! owlfold-laravel-php-session = { version = "0.2", features = ["database"] }
//! ```
//!
//! ```ignore
//! use laravel::prelude::*;
//! use owlfold_laravel_php_session::{PhpSession, PhpSessionConfig};
//!
//! async fn account(request: Request) -> laravel::Result<Response> {
//!     let config = PhpSessionConfig::from_env()?;
//!     match PhpSession::from_request(&request, &config).await?.and_then(|s| s.user_id()) {
//!         Some(user) => Ok(format!("Signed in as user {user}").into_response()),
//!         None => Ok(StatusCode::UNAUTHORIZED.into_response()),
//!     }
//! }
//! ```
//!
//! # Features
//!
//! | Feature | What it adds |
//! |---|---|
//! | `laravel` (default) | [`PhpSession::from_request`], [`PhpSession::load`], [`PhpSession::start`], [`PhpSession::save`] |
//! | `database` | PHP's `database` driver, through Laravel Rust's database connections |
//! | `redis` | PHP's `redis` driver, through Laravel Rust's Redis connections |
//! | `file` | PHP's `file` driver |
//!
//! Without `laravel`, the crate is a set of functions over strings and bytes: decrypt a cookie,
//! decode and encode session data, read and write PHP's `serialize()` format, write `Set-Cookie`.

pub mod config;
pub mod cookie;
pub mod serialize;
pub mod session;
pub mod set_cookie;
#[cfg(feature = "laravel")]
mod store;
pub mod unserialize;

pub use config::{
    ConfigError, CookieEncryption, CookieOptions, Driver, PhpSessionConfig, Serialization,
};
pub use cookie::{Recaller, decrypt_cookie, encrypt_cookie, is_valid_id, login_key, recaller_name};
pub use session::{
    PhpSession, RandomError, UserId, WriteError, password_hash_matches, random_token,
};
#[cfg(feature = "laravel")]
pub use store::Started;
