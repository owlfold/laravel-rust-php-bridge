//! Reading PHP's cache entries from Laravel Rust (the `database` and `redis` features).

use serde_json::Value;

use crate::config::{ConfigError, PhpCacheConfig, Store};

/// PHP's cache, read from Laravel Rust. Cheap to clone.
///
/// ```no_run
/// use laravel::prelude::*;
/// use owlfold_laravel_php_cache::PhpCache;
///
/// async fn card(request: Request) -> laravel::Result<Response> {
///     let cache = PhpCache::from_env()?; // PHP_CACHE_STORE, PHP_CACHE_PREFIX, …
///     if cache.get("og-card:ready:cards/42.jpg").await? != Some(serde_json::Value::Bool(true)) {
///         // Not rendered by PHP yet: let PHP answer.
///         return Ok(StatusCode::SERVICE_UNAVAILABLE.into_response());
///     }
///     Ok("ready".into_response())
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhpCache {
    config: PhpCacheConfig,
}

impl From<PhpCacheConfig> for PhpCache {
    fn from(config: PhpCacheConfig) -> Self {
        Self::new(config)
    }
}

impl PhpCache {
    /// The cache these settings describe.
    pub fn new(config: PhpCacheConfig) -> Self {
        Self { config }
    }

    /// The cache from `PHP_CACHE_*` variables; see [`PhpCacheConfig::from_env`].
    ///
    /// # Errors
    ///
    /// Fails when `PHP_CACHE_STORE` names a store this crate does not read.
    pub fn from_env() -> Result<Self, ConfigError> {
        PhpCacheConfig::from_env().map(Self::new)
    }

    /// The settings.
    pub fn config(&self) -> &PhpCacheConfig {
        &self.config
    }

    /// What PHP's `Cache::get($key)` returns, as JSON; `None` for a missing, expired or `null`
    /// entry, or one PHP could not read (see [`decode`](crate::decode)).
    ///
    /// # Errors
    ///
    /// Fails when the store cannot be reached, or when the store's feature (`database`, `redis`)
    /// is not enabled.
    pub async fn get(&self, key: &str) -> laravel::Result<Option<Value>> {
        Ok(self
            .get_stored(key)
            .await?
            .and_then(|stored| crate::decode(&stored, &self.config.store)))
    }

    /// PHP's `Cache::has($key)`: the entry is there and not `null`.
    ///
    /// # Errors
    ///
    /// As [`get`](Self::get).
    pub async fn has(&self, key: &str) -> laravel::Result<bool> {
        Ok(self.get(key).await?.is_some())
    }

    /// The entry exactly as the store keeps it (not decoded), when it is there and not expired.
    ///
    /// # Errors
    ///
    /// As [`get`](Self::get).
    pub async fn get_stored(&self, key: &str) -> laravel::Result<Option<String>> {
        let key = self.config.key(key);
        match &self.config.store {
            Store::Redis { connection } => read_redis(connection, key).await,
            Store::Database { connection, table } => {
                read_database(connection.as_deref(), table, key).await
            }
        }
    }
}

#[cfg(feature = "redis")]
async fn read_redis(connection: &str, key: String) -> laravel::Result<Option<String>> {
    use laravel::redis::{self, Commands};

    // Redis expires the key itself (PHP sets the TTL with the value).
    Ok(redis::connection(connection)?.get(key).await?)
}

#[cfg(not(feature = "redis"))]
async fn read_redis(_: &str, _: String) -> laravel::Result<Option<String>> {
    Err(laravel::Error::msg(
        "the PHP cache uses the redis store: enable the `redis` feature of owlfold-laravel-php-cache",
    ))
}

#[cfg(feature = "database")]
async fn read_database(
    connection: Option<&str>,
    table: &str,
    key: String,
) -> laravel::Result<Option<String>> {
    use laravel::db::{self, col};

    // DatabaseStore::many(): a row whose expiration is not after now is gone.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    let mut query = db::table(table.to_owned())
        .filter(col("key").eq(key))
        .filter(col("expiration").gt(now));
    if let Some(connection) = connection {
        query = query.connection(connection.to_owned());
    }
    query.value("value").await
}

#[cfg(not(feature = "database"))]
async fn read_database(_: Option<&str>, _: &str, _: String) -> laravel::Result<Option<String>> {
    Err(laravel::Error::msg(
        "the PHP cache uses the database store: enable the `database` feature of owlfold-laravel-php-cache",
    ))
}
