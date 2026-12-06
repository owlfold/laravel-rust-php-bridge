//! Read a PHP Laravel session from [Laravel Rust](https://laravel.com/rust/docs).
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
//! Every setting of PHP's `config/session.php` that changes how a session is stored has a
//! counterpart in [`PhpSessionConfig`], in code or in `PHP_SESSION_*` environment variables.
//!
//! The crate only reads. Signing in and out, remember-me logins, regenerating the session id and
//! keeping the session alive stay with PHP.
//!
//! # Example
//!
//! ```toml
//! [dependencies]
//! owlfold-laravel-php-session = { version = "0.1", features = ["database"] }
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
//! | `laravel` (default) | [`PhpSession::from_request`] and [`PhpSession::load`] |
//! | `database` | PHP's `database` driver, through Laravel Rust's database connections |
//! | `redis` | PHP's `redis` driver, through Laravel Rust's Redis connections |
//! | `file` | PHP's `file` driver |
//!
//! Without `laravel`, the crate is a set of functions over strings and bytes: decrypt a cookie,
//! decode session data, read PHP's `serialize()` format.

pub mod config;
pub mod cookie;
pub mod session;
#[cfg(feature = "laravel")]
mod store;
pub mod unserialize;

pub use config::{ConfigError, CookieEncryption, Driver, PhpSessionConfig, Serialization};
pub use cookie::{Recaller, decrypt_cookie, is_valid_id, login_key, recaller_name};
pub use session::{PhpSession, UserId, password_hash_matches};
