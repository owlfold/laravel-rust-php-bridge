//! Where PHP's cache lives: the store, the key prefix and the connection.
//!
//! Build a [`PhpCacheConfig`] in code, or read it from the environment with
//! [`PhpCacheConfig::from_env`]. The variables start with `PHP_CACHE_`, so they cannot clash with
//! Laravel Rust's own `CACHE_*` settings:
//!
//! | Variable | PHP setting | Default |
//! |---|---|---|
//! | `PHP_CACHE_STORE` | `CACHE_STORE`: `redis` or `database` | `database` |
//! | `PHP_CACHE_PREFIX` | the whole key prefix (see below) | Laravel's default for `PHP_APP_NAME` |
//! | `PHP_CACHE_CONNECTION` | the store's connection | `cache` (Redis), the default connection (database) |
//! | `PHP_CACHE_TABLE` | `DB_CACHE_TABLE` | `cache` |
//! | `PHP_APP_NAME` | `APP_NAME`, for the default prefix | `Laravel` |
//!
//! **The prefix** is everything before the key PHP's code passes to `Cache::put()`:
//!
//! - `database` store: `CACHE_PREFIX` (Laravel's default `Str::slug(APP_NAME).'-cache-'`);
//! - `redis` store: the Redis connection's `REDIS_PREFIX` (default `Str::slug(APP_NAME).'-database-'`)
//!   followed by `CACHE_PREFIX`, with nothing between them.
//!
//! Laravel Rust's `cache` Redis connection uses `REDIS_CACHE_DB`, the same database as PHP's
//! `cache` connection by default (1).

/// Which of PHP's cache stores holds the values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Store {
    /// PHP's `redis` store.
    Redis {
        /// Laravel Rust's Redis connection name (`cache` by default).
        connection: String,
    },
    /// PHP's `database` store.
    Database {
        /// Laravel Rust's database connection; `None` is the default connection.
        connection: Option<String>,
        /// The cache table (`cache` by default).
        table: String,
    },
}

impl Store {
    /// The `redis` store on Laravel Rust's `cache` connection.
    pub fn redis() -> Self {
        Self::Redis {
            connection: "cache".into(),
        }
    }

    /// The `database` store: the `cache` table on the default connection.
    pub fn database() -> Self {
        Self::Database {
            connection: None,
            table: "cache".into(),
        }
    }
}

/// A configuration value that could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError {
    /// The environment variable.
    pub variable: &'static str,
    /// What was wrong with it.
    pub message: String,
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.variable, self.message)
    }
}

impl std::error::Error for ConfigError {}

/// The PHP application's cache settings.
///
/// ```
/// use owlfold_laravel_php_cache::{PhpCacheConfig, Store};
///
/// let config = PhpCacheConfig::new(Store::redis(), "myapp-database-myapp-cache-");
/// assert_eq!(config.key("flag"), "myapp-database-myapp-cache-flag");
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhpCacheConfig {
    pub(crate) store: Store,
    pub(crate) prefix: String,
}

impl PhpCacheConfig {
    /// A store and the whole key prefix (see the [module docs](self)).
    pub fn new(store: Store, prefix: impl Into<String>) -> Self {
        Self {
            store,
            prefix: prefix.into(),
        }
    }

    /// The store.
    pub fn store(&self) -> &Store {
        &self.store
    }

    /// The whole key prefix.
    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    /// The key as PHP stores it: the prefix followed by `key`.
    pub fn key(&self, key: &str) -> String {
        format!("{}{key}", self.prefix)
    }

    /// The settings from `PHP_CACHE_*` variables (see the [module docs](self)).
    ///
    /// # Errors
    ///
    /// Fails when `PHP_CACHE_STORE` names a store this crate does not read.
    pub fn from_env() -> Result<Self, ConfigError> {
        // An empty PHP_CACHE_PREFIX is a real setting (no prefix); other empty variables are unset.
        Self::from_vars(|name| {
            std::env::var(name)
                .ok()
                .filter(|v| name == "PHP_CACHE_PREFIX" || !v.trim().is_empty())
        })
    }

    /// [`from_env`](Self::from_env) with another source of variables, e.g. a map in tests.
    ///
    /// # Errors
    ///
    /// Fails when `PHP_CACHE_STORE` names a store this crate does not read.
    pub fn from_vars(var: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let app_name = var("PHP_APP_NAME").unwrap_or_else(|| "Laravel".into());
        let connection = var("PHP_CACHE_CONNECTION").map(|c| c.trim().to_owned());
        let store = match var("PHP_CACHE_STORE").as_deref().map(str::trim) {
            None | Some("database") => Store::Database {
                connection,
                table: var("PHP_CACHE_TABLE")
                    .map_or_else(|| "cache".into(), |t| t.trim().to_owned()),
            },
            Some("redis") => Store::Redis {
                connection: connection.unwrap_or_else(|| "cache".into()),
            },
            Some(other) => {
                return Err(ConfigError {
                    variable: "PHP_CACHE_STORE",
                    message: format!("`{other}` is not supported: use database or redis"),
                });
            }
        };
        // The prefix is taken as written: it may be empty.
        let prefix = var("PHP_CACHE_PREFIX").unwrap_or_else(|| default_prefix(&app_name, &store));
        Ok(Self::new(store, prefix))
    }
}

/// Laravel's default prefix for a store: `Str::slug(APP_NAME).'-cache-'`, and for Redis the
/// connection prefix `Str::slug(APP_NAME).'-database-'` before it.
///
/// ```
/// use owlfold_laravel_php_cache::{Store, default_prefix};
///
/// assert_eq!(default_prefix("My App", &Store::database()), "my-app-cache-");
/// assert_eq!(default_prefix("My App", &Store::redis()), "my-app-database-my-app-cache-");
/// ```
pub fn default_prefix(app_name: &str, store: &Store) -> String {
    let slug = slug(app_name);
    match store {
        Store::Redis { .. } => format!("{slug}-database-{slug}-cache-"),
        Store::Database { .. } => format!("{slug}-cache-"),
    }
}

/// `Str::slug()` for ASCII names: lower case, every other run of characters one dash.
fn slug(value: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in value.chars() {
        if c.is_ascii_alphanumeric() {
            if dash && !out.is_empty() {
                out.push('-');
            }
            out.push(c.to_ascii_lowercase());
            dash = false;
        } else {
            dash = true;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn vars(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> + use<> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        move |name| map.get(name).cloned()
    }

    #[test]
    fn defaults_follow_laravel() {
        let config = PhpCacheConfig::from_vars(vars(&[])).unwrap();
        assert_eq!(config.store(), &Store::database());
        assert_eq!(config.prefix(), "laravel-cache-");

        let config = PhpCacheConfig::from_vars(vars(&[
            ("PHP_CACHE_STORE", "redis"),
            ("PHP_APP_NAME", "Dev Sense"),
        ]))
        .unwrap();
        assert_eq!(config.store(), &Store::redis());
        assert_eq!(config.prefix(), "dev-sense-database-dev-sense-cache-");
    }

    #[test]
    fn variables_override_the_defaults() {
        let config = PhpCacheConfig::from_vars(vars(&[
            ("PHP_CACHE_STORE", "database"),
            ("PHP_CACHE_CONNECTION", "php"),
            ("PHP_CACHE_TABLE", "app_cache"),
            ("PHP_CACHE_PREFIX", "site-"),
        ]))
        .unwrap();
        assert_eq!(
            config.store(),
            &Store::Database {
                connection: Some("php".into()),
                table: "app_cache".into()
            }
        );
        assert_eq!(config.key("a"), "site-a");
    }

    #[test]
    fn unknown_stores_are_refused() {
        let error =
            PhpCacheConfig::from_vars(vars(&[("PHP_CACHE_STORE", "memcached")])).unwrap_err();
        assert_eq!(error.variable, "PHP_CACHE_STORE");
    }
}
