//! Read values a **PHP Laravel** application put in its cache, from **Laravel Rust**.
//!
//! A Laravel Rust service that runs next to a PHP Laravel application often needs a flag or a small
//! value PHP keeps in its cache: "this image is rendered", "this feature is on", a counter. Laravel
//! Rust's own cache encodes values as JSON, while PHP stores them with `serialize()` under its own
//! key prefixes, so the two do not read each other's entries. This crate reads PHP's entries the way
//! PHP's `Cache::get()` does:
//!
//! - the `redis` store: the key is the Redis connection prefix (`REDIS_PREFIX`) followed by the cache
//!   prefix (`CACHE_PREFIX`), with nothing between them; numbers are stored as they are, everything
//!   else with `serialize()`;
//! - the `database` store: the `cache` table, rows past their `expiration` do not count; values with
//!   a NUL byte are base64 on PostgreSQL and SQLite.
//!
//! It only reads. Writing, locks, tags and the other stores stay with PHP.
//!
//! With the `laravel` feature (on by default) and the store's feature, [`PhpCache`] reads an entry
//! for a request; see its example. The decoding itself needs no Laravel Rust:
//!
//! ```
//! use owlfold_laravel_php_cache::{PhpCacheConfig, Store, decode};
//!
//! let config = PhpCacheConfig::new(Store::database(), "myapp-cache-");
//! assert_eq!(config.key("flag"), "myapp-cache-flag");
//! // A row PHP wrote with Cache::put('flag', true):
//! assert_eq!(decode("b:1;", config.store()), Some(serde_json::Value::Bool(true)));
//! ```
//!
//! Without the `laravel` feature the crate is a set of plain functions: build the full key and
//! decode a stored value ([`decode`]).

pub mod config;
pub mod value;

#[cfg(feature = "laravel")]
mod store;

pub use config::{ConfigError, PhpCacheConfig, Store, default_prefix};
pub use value::{decode, decode_raw, is_numeric};

#[cfg(feature = "laravel")]
pub use store::PhpCache;
