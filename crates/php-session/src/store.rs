//! Reading and writing a session for a Laravel Rust request (the `laravel` feature) in the PHP
//! driver's store (the `database`, `redis` and `file` features).

use laravel::http::Request;
use laravel_core::crypt::Encrypter;

use crate::config::{Driver, PhpSessionConfig};
use crate::cookie::session_id;
use crate::session::{PhpSession, UserId, decode_data};

/// What PHP's `StartSession` middleware would find for a request; see [`PhpSession::start`].
#[derive(Debug, Clone, PartialEq)]
pub enum Started {
    /// No session cookie: a new session with a new id and `_token`, not stored yet.
    New(PhpSession),
    /// The visitor's stored session.
    Stored(PhpSession),
    /// A session cookie that leads to no session this crate can read: made with another key or
    /// for another cookie, an id PHP would not accept, no stored session, an expired one, data PHP
    /// would not read. PHP would start an empty session here (under a new id, or under the same id
    /// when the row is gone or expired); this crate leaves that case to PHP.
    Unusable,
}

/// One session as a store returned it: the raw stored value and the session data in it.
struct Read {
    stored: Vec<u8>,
    data: Vec<u8>,
}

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

    /// The session PHP's `StartSession` middleware would work with for this request: a
    /// [new](Started::New) one when the request has no session cookie, the [stored](Started::Stored)
    /// one its cookie names, or [`Started::Unusable`] for a cookie that leads to no readable
    /// session — answer that request from PHP.
    ///
    /// ```no_run
    /// use laravel::prelude::*;
    /// use owlfold_laravel_php_session::{PhpSession, PhpSessionConfig, Started};
    ///
    /// async fn page(request: Request) -> laravel::Result<Response> {
    ///     let config = PhpSessionConfig::from_env()?;
    ///     let mut session = match PhpSession::start(&request, &config).await? {
    ///         Started::New(session) | Started::Stored(session) => session,
    ///         Started::Unusable => return Ok(StatusCode::SERVICE_UNAVAILABLE.into_response()),
    ///     };
    ///     let html = format!("<input type=hidden name=_token value={}>", session.token().unwrap_or(""));
    ///     session.set_previous(&request.full_url(), Some("page"));
    ///     if !session.save(&request, &config).await? {
    ///         // Changed by another request meanwhile: let PHP answer.
    ///         return Ok(StatusCode::SERVICE_UNAVAILABLE.into_response());
    ///     }
    ///     let now = std::time::SystemTime::now()
    ///         .duration_since(std::time::UNIX_EPOCH)?
    ///         .as_secs() as i64;
    ///     let cookies = session.cookie_headers(&config, request.encrypter()?, request.is_secure(), now)?;
    ///     let mut response = html.into_response();
    ///     for cookie in cookies {
    ///         response.headers_mut().append("set-cookie", cookie.parse()?);
    ///     }
    ///     Ok(response)
    /// }
    /// ```
    ///
    /// # Errors
    ///
    /// Fails when the application has no valid `APP_KEY`, when the store cannot be reached, when
    /// the driver's feature is not enabled, or when the operating system cannot provide random
    /// bytes for a new session.
    pub async fn start(request: &Request, config: &PhpSessionConfig) -> laravel::Result<Started> {
        if request.cookie(&config.cookie).is_none() {
            return Self::fresh(config)
                .map(Started::New)
                .map_err(|error| laravel::Error::msg(error.to_string()));
        }
        Ok(match Self::from_request(request, config).await? {
            Some(session) => Started::Stored(session),
            None => Started::Unusable,
        })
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
        let Some(read) = read(id, config).await? else {
            return Ok(None);
        };
        Ok(
            decode_data(&read.data, config, encrypter).map(|attributes| {
                let mut session = Self::new(id, attributes, config);
                session.stored = Some(read.stored);
                session
            }),
        )
    }

    /// `Store::save()` as PHP's `StartSession` runs it at the end of a request: flash data aged
    /// ([`age_flash_data`](Self::age_flash_data)), the data serialized and encrypted as configured,
    /// and written with what PHP's driver writes next to it (`database`: `user_id`, `ip_address`,
    /// the first 500 characters of `user_agent`, `last_activity`; `redis`: the lifetime as TTL).
    ///
    /// Safer than PHP in two ways, so a Rust page never overwrites what PHP wrote:
    ///
    /// - a new session is inserted only if its id is free (PHP would update a row with the same
    ///   id): with 40 random letters and digits a clash does not happen, and if it did, this is
    ///   an error;
    /// - a stored session is written only if it still holds what it held when it was loaded
    ///   (`database`: `payload` compared in the `UPDATE`; `redis`: compared and set in one Lua
    ///   script; `file`: compared just before writing). Otherwise nothing is written and the
    ///   result is `false`: another request (a sign-in, a form) changed the session meanwhile, so
    ///   answer that request from PHP rather than with this session's cookie.
    ///
    /// # Errors
    ///
    /// Fails when the application has no valid `APP_KEY`, when the data cannot be written as PHP
    /// writes it, when the store refuses the write or cannot be reached, or when the driver's
    /// feature is not enabled.
    pub async fn save(
        &mut self,
        request: &Request,
        config: &PhpSessionConfig,
    ) -> laravel::Result<bool> {
        self.age_flash_data();
        let data = self
            .encode_data(config, request.encrypter()?)
            .map_err(|error| laravel::Error::msg(error.to_string()))?;
        let row = Row {
            id: self.id().to_owned(),
            data,
            user_id: self.user_id().as_ref().and_then(UserId::as_i64),
            ip_address: request.ip().to_string(),
            user_agent: user_agent(request),
            previous: self.stored.clone(),
        };
        let written = write(&row, config).await?;
        let saved = written.is_some();
        if let Some(stored) = written {
            self.stored = Some(stored);
        }
        Ok(saved)
    }
}

/// What a driver writes for one session.
// Only the database driver writes every column.
#[cfg_attr(not(feature = "database"), allow(dead_code))]
struct Row {
    id: String,
    /// The session data, as `Store::save()` hands it to the driver.
    data: String,
    user_id: Option<i64>,
    ip_address: String,
    user_agent: String,
    /// The stored value it was loaded with; `None` for a new session.
    previous: Option<Vec<u8>>,
}

/// `DatabaseSessionHandler::userAgent()`: the header as UTF-8 (invalid bytes as `?`), at most
/// 500 characters.
fn user_agent(request: &Request) -> String {
    let raw = request
        .headers()
        .get("user-agent")
        .map_or_else(String::new, |value| {
            String::from_utf8_lossy(value.as_bytes()).replace('\u{FFFD}', "?")
        });
    raw.chars().take(500).collect()
}

/// The session as the PHP driver's `read()` returns it, or `None` when there is none.
async fn read(id: &str, config: &PhpSessionConfig) -> laravel::Result<Option<Read>> {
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

/// Write the session; `Some(stored value)` when written, `None` when the stored session changed.
async fn write(row: &Row, config: &PhpSessionConfig) -> laravel::Result<Option<Vec<u8>>> {
    match &config.driver {
        Driver::Database { connection, table } => {
            write_database(row, connection.as_deref(), table).await
        }
        Driver::Redis {
            connection,
            prefix,
            serialized,
        } => write_redis(row, connection, prefix, *serialized, config).await,
        Driver::File { path } => write_file(row, path).await,
    }
}

/// The Unix time now.
#[cfg(any(feature = "database", feature = "file"))]
fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// The oldest `last_activity` (or file time) PHP still accepts, plus the margin.
#[cfg(any(feature = "database", feature = "file"))]
fn oldest_accepted(config: &PhpSessionConfig) -> i64 {
    let lifetime = i64::try_from(config.lifetime.as_secs()).unwrap_or(i64::MAX);
    let margin = i64::try_from(config.expiry_margin.as_secs()).unwrap_or(i64::MAX);
    now().saturating_sub(lifetime).saturating_add(margin)
}

#[cfg(feature = "database")]
async fn read_database(
    id: &str,
    connection: Option<&str>,
    table: &str,
    config: &PhpSessionConfig,
) -> laravel::Result<Option<Read>> {
    use laravel::db::{self, col};

    // DatabaseSessionHandler::expired(): a row older than the lifetime is no session.
    let mut query = db::table(table.to_owned())
        .filter(col("id").eq(id.to_owned()))
        .filter(col("last_activity").ge(oldest_accepted(config)));
    if let Some(connection) = connection {
        query = query.connection(connection.to_owned());
    }
    let payload: Option<String> = query.value("payload").await?;
    Ok(payload.and_then(|payload| {
        let data = crate::session::decode_database_payload(&payload)?;
        Some(Read {
            stored: payload.into_bytes(),
            data,
        })
    }))
}

#[cfg(feature = "database")]
async fn write_database(
    row: &Row,
    connection: Option<&str>,
    table: &str,
) -> laravel::Result<Option<Vec<u8>>> {
    use laravel::db::{self, col};

    let payload = crate::session::encode_database_payload(&row.data);
    let values = db::values! {
        payload: payload.clone(),
        last_activity: now(),
        user_id: row.user_id,
        ip_address: row.ip_address.clone(),
        user_agent: row.user_agent.clone(),
    };
    let mut query = db::table(table.to_owned());
    if let Some(connection) = connection {
        query = query.connection(connection.to_owned());
    }
    let written = match &row.previous {
        // DatabaseSessionHandler::performInsert(), without its fallback to an update.
        None => query.insert(values.set("id", row.id.clone())).await? == 1,
        // performUpdate(), only while the row holds what was loaded.
        Some(previous) => {
            let previous = String::from_utf8_lossy(previous).into_owned();
            query
                .filter(col("id").eq(row.id.clone()))
                .filter(col("payload").eq(previous))
                .update(values)
                .await?
                == 1
        }
    };
    Ok(written.then(|| payload.into_bytes()))
}

#[cfg(not(feature = "database"))]
#[allow(clippy::unused_async)] // the signature of the real driver
async fn read_database(
    _: &str,
    _: Option<&str>,
    _: &str,
    _: &PhpSessionConfig,
) -> laravel::Result<Option<Read>> {
    Err(no_feature("database"))
}

#[cfg(not(feature = "database"))]
#[allow(clippy::unused_async)] // the signature of the real driver
async fn write_database(_: &Row, _: Option<&str>, _: &str) -> laravel::Result<Option<Vec<u8>>> {
    Err(no_feature("database"))
}

#[cfg(feature = "redis")]
async fn read_redis(
    id: &str,
    connection: &str,
    prefix: &str,
    serialized: bool,
) -> laravel::Result<Option<Read>> {
    use laravel::redis::{self, Commands};

    // The key expires with the session: Laravel's cache sets its TTL to the lifetime.
    let value: Option<String> = redis::connection(connection)?
        .get(format!("{prefix}{id}"))
        .await?;
    Ok(value.and_then(|value| {
        let data = crate::session::decode_cache_value(value.as_bytes(), serialized)?;
        Some(Read {
            stored: value.into_bytes(),
            data,
        })
    }))
}

/// Compare and set in one step: write `ARGV[2]` with the TTL `ARGV[3]` only while the key holds
/// `ARGV[1]`.
#[cfg(feature = "redis")]
const REDIS_COMPARE_AND_SET: &str = "if redis.call('GET', KEYS[1]) == ARGV[1] then \
     redis.call('SET', KEYS[1], ARGV[2], 'EX', ARGV[3]) return 1 else return 0 end";

#[cfg(feature = "redis")]
async fn write_redis(
    row: &Row,
    connection: &str,
    prefix: &str,
    serialized: bool,
    config: &PhpSessionConfig,
) -> laravel::Result<Option<Vec<u8>>> {
    use laravel::redis;

    let key = format!("{prefix}{}", row.id);
    let value = crate::session::encode_cache_value(&row.data, serialized);
    // RedisStore::put(): SETEX with max(1, lifetime in seconds).
    let ttl = config.lifetime.as_secs().max(1);
    let redis = redis::connection(connection)?;
    let written = match &row.previous {
        None => {
            let reply: Option<String> = redis
                .command("SET")
                .arg(&key)
                .arg(&value)
                .arg("EX")
                .arg(ttl)
                .arg("NX")
                .await?;
            reply.is_some()
        }
        Some(previous) => {
            let previous = String::from_utf8_lossy(previous).into_owned();
            let changed: i64 = redis
                .eval(REDIS_COMPARE_AND_SET)
                .key(&key)
                .arg(previous)
                .arg(&value)
                .arg(ttl)
                .await?;
            changed == 1
        }
    };
    Ok(written.then(|| value.into_bytes()))
}

#[cfg(not(feature = "redis"))]
#[allow(clippy::unused_async)] // the signature of the real driver
async fn read_redis(_: &str, _: &str, _: &str, _: bool) -> laravel::Result<Option<Read>> {
    Err(no_feature("redis"))
}

#[cfg(not(feature = "redis"))]
#[allow(clippy::unused_async)] // the signature of the real driver
async fn write_redis(
    _: &Row,
    _: &str,
    _: &str,
    _: bool,
    _: &PhpSessionConfig,
) -> laravel::Result<Option<Vec<u8>>> {
    Err(no_feature("redis"))
}

#[cfg(feature = "file")]
async fn read_file(
    id: &str,
    folder: &std::path::Path,
    config: &PhpSessionConfig,
) -> laravel::Result<Option<Read>> {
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
    Ok(tokio::fs::read(&path).await.ok().map(|data| Read {
        stored: data.clone(),
        data,
    }))
}

#[cfg(feature = "file")]
async fn write_file(row: &Row, folder: &std::path::Path) -> laravel::Result<Option<Vec<u8>>> {
    use tokio::io::AsyncWriteExt;

    // The id is 40 letters and digits, so the path stays in the folder.
    if !crate::cookie::is_valid_id(&row.id) {
        return Err(laravel::Error::msg("not a session id PHP would accept"));
    }
    let path = folder.join(&row.id);
    let data = row.data.as_bytes();
    match &row.previous {
        None => {
            // A new session only where no file is: create_new fails on an existing one.
            let mut file = tokio::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .await
                .map_err(|error| laravel::Error::msg(format!("session file: {error}")))?;
            file.write_all(data)
                .await
                .map_err(|error| laravel::Error::msg(format!("session file: {error}")))?;
        }
        Some(previous) => {
            // Compared right before writing; files have no atomic compare-and-set.
            if tokio::fs::read(&path).await.ok().as_ref() != Some(previous) {
                return Ok(None);
            }
            tokio::fs::write(&path, data)
                .await
                .map_err(|error| laravel::Error::msg(format!("session file: {error}")))?;
        }
    }
    Ok(Some(data.to_vec()))
}

#[cfg(not(feature = "file"))]
#[allow(clippy::unused_async)] // the signature of the real driver
async fn read_file(
    _: &str,
    _: &std::path::Path,
    _: &PhpSessionConfig,
) -> laravel::Result<Option<Read>> {
    Err(no_feature("file"))
}

#[cfg(not(feature = "file"))]
#[allow(clippy::unused_async)] // the signature of the real driver
async fn write_file(_: &Row, _: &std::path::Path) -> laravel::Result<Option<Vec<u8>>> {
    Err(no_feature("file"))
}

#[cfg(not(all(feature = "database", feature = "redis", feature = "file")))]
fn no_feature(driver: &str) -> laravel::Error {
    laravel::Error::msg(format!(
        "the PHP session uses the {driver} driver: enable the `{driver}` feature of owlfold-laravel-php-session"
    ))
}
