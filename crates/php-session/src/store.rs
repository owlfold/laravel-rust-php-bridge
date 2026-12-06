//! Reading a session for a Laravel Rust request (the `laravel` feature) from the PHP driver's
//! store (the `database`, `redis` and `file` features).

use laravel::http::Request;
use laravel_core::crypt::Encrypter;

use crate::config::{Driver, PhpSessionConfig};
use crate::cookie::session_id;
use crate::session::{PhpSession, decode_data};

impl PhpSession {
    /// The PHP session of this request: the session cookie, then the session in PHP's store.
    ///
    /// `Ok(None)` whenever PHP itself would not find a session: no cookie, a cookie made with
    /// another key or for another cookie name, an id PHP would not accept, no stored session, an
    /// expired one (minus the configured margin), or data PHP would not read.
    ///
    /// ```no_run
    /// use laravel::prelude::*;
    /// use owlfold_laravel_php_session::{PhpSession, PhpSessionConfig};
    ///
    /// async fn dashboard(request: Request) -> laravel::Result<Response> {
    ///     let config = PhpSessionConfig::from_env()?;
    ///     let Some(user) = PhpSession::from_request(&request, &config).await?.and_then(|s| s.user_id()) else {
    ///         // Not signed in on the PHP side: let PHP answer.
    ///         return Ok(StatusCode::SERVICE_UNAVAILABLE.into_response());
    ///     };
    ///     Ok(format!("Hello, user {user}").into_response())
    /// }
    /// ```
    ///
    /// # Errors
    ///
    /// Fails when the application has no valid `APP_KEY`, when the store cannot be reached, or when
    /// the driver's feature (`database`, `redis`, `file`) is not enabled.
    pub async fn from_request(
        request: &Request,
        config: &PhpSessionConfig,
    ) -> laravel::Result<Option<Self>> {
        let Some(cookie) = request.cookie(&config.cookie) else {
            return Ok(None);
        };
        let encrypter = request.encrypter()?;
        let Some(id) = session_id(&cookie, config, encrypter) else {
            return Ok(None);
        };
        Self::load(&id, config, encrypter).await
    }

    /// The session with this id, from PHP's store. `id` must already be a valid session id
    /// ([`is_valid_id`](crate::is_valid_id)); [`from_request`](Self::from_request) checks it.
    ///
    /// # Errors
    ///
    /// Fails when the store cannot be reached, or when the driver's feature is not enabled.
    pub async fn load(
        id: &str,
        config: &PhpSessionConfig,
        encrypter: &Encrypter,
    ) -> laravel::Result<Option<Self>> {
        if !crate::cookie::is_valid_id(id) {
            return Ok(None);
        }
        let Some(data) = read(id, config).await? else {
            return Ok(None);
        };
        Ok(decode_data(&data, config, encrypter)
            .map(|attributes| Self::new(id, attributes, config)))
    }
}

/// The session data as the PHP driver's `read()` returns it, or `None` when there is none.
async fn read(id: &str, config: &PhpSessionConfig) -> laravel::Result<Option<Vec<u8>>> {
    match &config.driver {
        Driver::Database { connection, table } => {
            read_database(id, connection.as_deref(), table, config).await
        }
        Driver::Redis {
            connection,
            prefix,
            serialized,
        } => read_redis(id, connection, prefix, *serialized).await,
        Driver::File { path } => read_file(id, path, config).await,
    }
}

/// The oldest `last_activity` (or file time) PHP still accepts, plus the margin.
#[cfg(any(feature = "database", feature = "file"))]
fn oldest_accepted(config: &PhpSessionConfig) -> i64 {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    let lifetime = i64::try_from(config.lifetime.as_secs()).unwrap_or(i64::MAX);
    let margin = i64::try_from(config.expiry_margin.as_secs()).unwrap_or(i64::MAX);
    now.saturating_sub(lifetime).saturating_add(margin)
}

#[cfg(feature = "database")]
async fn read_database(
    id: &str,
    connection: Option<&str>,
    table: &str,
    config: &PhpSessionConfig,
) -> laravel::Result<Option<Vec<u8>>> {
    use laravel::db::{self, col};

    // DatabaseSessionHandler::expired(): a row older than the lifetime is no session.
    let mut query = db::table(table.to_owned())
        .filter(col("id").eq(id.to_owned()))
        .filter(col("last_activity").ge(oldest_accepted(config)));
    if let Some(connection) = connection {
        query = query.connection(connection.to_owned());
    }
    let payload: Option<String> = query.value("payload").await?;
    Ok(payload.and_then(|p| crate::session::decode_database_payload(&p)))
}

#[cfg(not(feature = "database"))]
async fn read_database(
    _: &str,
    _: Option<&str>,
    _: &str,
    _: &PhpSessionConfig,
) -> laravel::Result<Option<Vec<u8>>> {
    Err(laravel::Error::msg(
        "the PHP session uses the database driver: enable the `database` feature of owlfold-laravel-php-session",
    ))
}

#[cfg(feature = "redis")]
async fn read_redis(
    id: &str,
    connection: &str,
    prefix: &str,
    serialized: bool,
) -> laravel::Result<Option<Vec<u8>>> {
    use laravel::redis::{self, Commands};

    // The key expires with the session: Laravel's cache sets its TTL to the lifetime.
    let value: Option<String> = redis::connection(connection)?
        .get(format!("{prefix}{id}"))
        .await?;
    Ok(value.and_then(|v| crate::session::decode_cache_value(v.as_bytes(), serialized)))
}

#[cfg(not(feature = "redis"))]
async fn read_redis(_: &str, _: &str, _: &str, _: bool) -> laravel::Result<Option<Vec<u8>>> {
    Err(laravel::Error::msg(
        "the PHP session uses the redis driver: enable the `redis` feature of owlfold-laravel-php-session",
    ))
}

#[cfg(feature = "file")]
async fn read_file(
    id: &str,
    folder: &std::path::Path,
    config: &PhpSessionConfig,
) -> laravel::Result<Option<Vec<u8>>> {
    // FileSessionHandler::read(): the file, if it was written within the lifetime. The id is 40
    // letters and digits (checked by `load`), so it cannot leave the folder.
    let path = folder.join(id);
    let Ok(metadata) = tokio::fs::metadata(&path).await else {
        return Ok(None);
    };
    let modified = metadata
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    if !metadata.is_file() || modified < oldest_accepted(config) {
        return Ok(None);
    }
    Ok(tokio::fs::read(&path).await.ok())
}

#[cfg(not(feature = "file"))]
async fn read_file(
    _: &str,
    _: &std::path::Path,
    _: &PhpSessionConfig,
) -> laravel::Result<Option<Vec<u8>>> {
    Err(laravel::Error::msg(
        "the PHP session uses the file driver: enable the `file` feature of owlfold-laravel-php-session",
    ))
}
