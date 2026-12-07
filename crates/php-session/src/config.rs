//! How the PHP application stores its sessions: the mirror of its `config/session.php`.
//!
//! Every option has a default that matches a fresh Laravel 13 application, and can be set in code
//! or from the environment with [`PhpSessionConfig::from_env`]. The variables start with
//! `PHP_SESSION_`, so they never collide with the `SESSION_*` variables that Laravel Rust reads for
//! its own sessions. Copy the values from the PHP application's `.env` and `config/session.php`.

use std::path::PathBuf;
use std::time::Duration;

/// `sha1` of this class name is part of the session keys of a guard: `login_web_<sha1>`.
pub const DEFAULT_GUARD_CLASS: &str = "Illuminate\\Auth\\SessionGuard";

/// Where PHP keeps session data: `session.driver`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Driver {
    /// `'driver' => 'database'`: a row in a table (the default in Laravel 11+).
    Database {
        /// Laravel Rust's database connection, by name; `None` for the default connection.
        /// PHP: `session.connection` (`SESSION_CONNECTION`).
        connection: Option<String>,
        /// PHP: `session.table` (`SESSION_TABLE`), `sessions` by default.
        table: String,
    },
    /// `'driver' => 'redis'`: a key in Redis, through Laravel's cache store.
    Redis {
        /// Laravel Rust's Redis connection, by name. Point it at the same Redis database as PHP's
        /// connection: PHP uses `session.connection`, or its `default` connection when that is
        /// empty.
        connection: String,
        /// Everything before the session id in the Redis key: PHP's Redis connection prefix
        /// (`database.redis.options.prefix`, `REDIS_PREFIX`) followed by `session.prefix`, or by
        /// the cache prefix (`cache.prefix`, `CACHE_PREFIX`) when `session.prefix` is not set.
        /// Laravel joins them with nothing in between.
        prefix: String,
        /// Whether Laravel's cache serialized the value (`s:N:"…";`). True unless PHP's Redis
        /// client (phpredis) is configured with its own serializer.
        serialized: bool,
    },
    /// `'driver' => 'file'`: one file per session.
    File {
        /// PHP: `session.files`, `storage/framework/sessions` of the PHP application.
        path: PathBuf,
    },
}

impl Driver {
    /// The `database` driver on the default connection and the `sessions` table.
    pub fn database() -> Self {
        Self::Database {
            connection: None,
            table: "sessions".into(),
        }
    }

    /// The `redis` driver on a Laravel Rust Redis connection, with the full key prefix.
    pub fn redis(connection: impl Into<String>, prefix: impl Into<String>) -> Self {
        Self::Redis {
            connection: connection.into(),
            prefix: prefix.into(),
            serialized: true,
        }
    }

    /// The `file` driver reading the PHP application's session folder.
    pub fn file(path: impl Into<PathBuf>) -> Self {
        Self::File { path: path.into() }
    }
}

/// How PHP wrote the session data: `session.serialization`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum Serialization {
    /// PHP's `serialize()`: Laravel's default when `config/session.php` does not set it.
    #[default]
    Php,
    /// `'serialization' => 'json'`.
    Json,
}

/// How the session cookie reaches this code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum CookieEncryption {
    /// PHP's `EncryptCookies` encrypted it and this crate decrypts it with the application key:
    /// for routes outside Laravel Rust's `web` middleware group. The default.
    #[default]
    Php,
    /// Laravel Rust's `EncryptCookies` (the first middleware of the `web` group) has already
    /// decrypted and checked it. Use for routes in the `web` group, with the same `APP_KEY`.
    DecryptedByFramework,
    /// The PHP application lists the session cookie in `EncryptCookies::except`: the cookie holds
    /// the session id as is.
    None,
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

/// The PHP application's session settings.
///
/// ```
/// use owlfold_laravel_php_session::{Driver, PhpSessionConfig, Serialization};
///
/// let config = PhpSessionConfig::new(Driver::database())
///     .cookie("myapp_session")
///     .serialization(Serialization::Json)
///     .lifetime_minutes(240);
/// assert_eq!(config.cookie_name(), "myapp_session");
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhpSessionConfig {
    pub(crate) driver: Driver,
    pub(crate) cookie: String,
    pub(crate) cookie_encryption: CookieEncryption,
    pub(crate) lifetime: Duration,
    pub(crate) expiry_margin: Duration,
    pub(crate) encrypt: bool,
    pub(crate) serialization: Serialization,
    pub(crate) guard: String,
    pub(crate) guard_class: String,
    pub(crate) cookie_options: CookieOptions,
}

/// The attributes PHP gives the session cookie and the `XSRF-TOKEN` cookie: `session.path`,
/// `domain`, `secure`, `http_only`, `same_site`, `partitioned` and `expire_on_close`. Only
/// needed to start or refresh a session ([`PhpSession::cookie_headers`](crate::PhpSession::cookie_headers)).
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // one field per PHP setting
pub struct CookieOptions {
    /// `session.path` (`SESSION_PATH`), `/` by default.
    pub path: String,
    /// `session.domain` (`SESSION_DOMAIN`), none by default.
    pub domain: Option<String>,
    /// `session.secure` (`SESSION_SECURE_COOKIE`). `None` (the default): `secure` exactly when the
    /// request came over HTTPS, as Symfony decides for a cookie without the setting.
    pub secure: Option<bool>,
    /// `session.http_only` (`SESSION_HTTP_ONLY`), true by default. The `XSRF-TOKEN` cookie is
    /// never `httponly`: JavaScript reads it.
    pub http_only: bool,
    /// `session.same_site` (`SESSION_SAME_SITE`), lower case: `lax` by default, `None` for none.
    pub same_site: Option<String>,
    /// `session.partitioned` (`SESSION_PARTITIONED_COOKIE`).
    pub partitioned: bool,
    /// `session.expire_on_close` (`SESSION_EXPIRE_ON_CLOSE`): the session cookie ends with the
    /// browser. The `XSRF-TOKEN` cookie keeps the lifetime either way, as in PHP.
    pub expire_on_close: bool,
    /// Whether PHP's CSRF middleware sends the `XSRF-TOKEN` cookie (Laravel does unless it was
    /// switched off or set to check the origin only). True by default.
    pub xsrf_cookie: bool,
}

impl Default for CookieOptions {
    fn default() -> Self {
        Self {
            path: "/".into(),
            domain: None,
            secure: None,
            http_only: true,
            same_site: Some("lax".into()),
            partitioned: false,
            expire_on_close: false,
            xsrf_cookie: true,
        }
    }
}

impl PhpSessionConfig {
    /// Laravel's defaults for everything but the driver: cookie `laravel_session`, 120 minutes,
    /// not encrypted, `serialize()`, guard `web`.
    pub fn new(driver: Driver) -> Self {
        Self {
            driver,
            cookie: "laravel_session".into(),
            cookie_encryption: CookieEncryption::Php,
            lifetime: Duration::from_hours(2),
            expiry_margin: Duration::from_secs(5),
            encrypt: false,
            serialization: Serialization::Php,
            guard: "web".into(),
            guard_class: DEFAULT_GUARD_CLASS.into(),
            cookie_options: CookieOptions::default(),
        }
    }

    /// The cookie attributes; see [`CookieOptions`].
    #[must_use]
    pub fn cookie_options(mut self, options: CookieOptions) -> Self {
        self.cookie_options = options;
        self
    }

    /// The cookie attributes.
    pub fn cookie_attributes(&self) -> &CookieOptions {
        &self.cookie_options
    }

    /// How the session cookie arrives; see [`CookieEncryption`].
    pub fn cookie_encryption_mode(&self) -> CookieEncryption {
        self.cookie_encryption
    }

    /// `session.serialization`.
    pub fn serialization_format(&self) -> Serialization {
        self.serialization
    }

    /// `session.encrypt`.
    pub fn encrypts(&self) -> bool {
        self.encrypt
    }

    /// The session cookie's name: `session.cookie` (`SESSION_COOKIE`). Laravel's default is the
    /// snake case of `APP_NAME` followed by `_session`; see [`default_cookie_name`].
    #[must_use]
    pub fn cookie(mut self, name: impl Into<String>) -> Self {
        self.cookie = name.into();
        self
    }

    /// How the cookie arrives; see [`CookieEncryption`].
    #[must_use]
    pub fn cookie_encryption(mut self, encryption: CookieEncryption) -> Self {
        self.cookie_encryption = encryption;
        self
    }

    /// `session.lifetime` (`SESSION_LIFETIME`), in minutes.
    #[must_use]
    pub fn lifetime_minutes(mut self, minutes: u64) -> Self {
        self.lifetime = Duration::from_secs(minutes.saturating_mul(60));
        self
    }

    /// How long before PHP would drop a session this crate already treats it as gone, so clocks a
    /// few seconds apart cannot make Rust accept a session PHP has just expired. 5 seconds by
    /// default. Applies to the `database` and `file` drivers (Redis expires keys itself).
    #[must_use]
    pub fn expiry_margin(mut self, margin: Duration) -> Self {
        self.expiry_margin = margin;
        self
    }

    /// `session.encrypt` (`SESSION_ENCRYPT`): whether PHP encrypts the stored session data.
    #[must_use]
    pub fn encrypt(mut self, encrypt: bool) -> Self {
        self.encrypt = encrypt;
        self
    }

    /// `session.serialization`.
    #[must_use]
    pub fn serialization(mut self, serialization: Serialization) -> Self {
        self.serialization = serialization;
        self
    }

    /// The auth guard whose user [`PhpSession::user_id`](crate::PhpSession::user_id) reads:
    /// `web` by default.
    #[must_use]
    pub fn guard(mut self, guard: impl Into<String>) -> Self {
        self.guard = guard.into();
        self
    }

    /// The PHP class of the guard, when the application uses its own subclass of
    /// `Illuminate\Auth\SessionGuard`: Laravel names the session keys after `static::class`.
    #[must_use]
    pub fn guard_class(mut self, class: impl Into<String>) -> Self {
        self.guard_class = class.into();
        self
    }

    /// The driver.
    pub fn driver(&self) -> &Driver {
        &self.driver
    }

    /// The session cookie's name.
    pub fn cookie_name(&self) -> &str {
        &self.cookie
    }

    /// The session lifetime.
    pub fn lifetime(&self) -> Duration {
        self.lifetime
    }

    /// Read the settings from `PHP_SESSION_*` environment variables (Laravel Rust loads `.env`
    /// into the environment). Unset variables keep Laravel's defaults.
    ///
    /// | Variable | PHP setting | Default |
    /// |---|---|---|
    /// | `PHP_SESSION_DRIVER` | `session.driver`: `database`, `redis` or `file` | `database` |
    /// | `PHP_SESSION_CONNECTION` | `session.connection`, as a Laravel Rust connection name | database: default; redis: `default` |
    /// | `PHP_SESSION_TABLE` | `session.table` | `sessions` |
    /// | `PHP_SESSION_REDIS_PREFIX` | Redis key prefix (see [`Driver::Redis`]) | from `PHP_APP_NAME` |
    /// | `PHP_SESSION_REDIS_SERIALIZED` | Laravel serialized the Redis value | `true` |
    /// | `PHP_SESSION_FILES` | `session.files` | required for `file` |
    /// | `PHP_SESSION_COOKIE` | `session.cookie` | from `PHP_APP_NAME` |
    /// | `PHP_SESSION_COOKIE_ENCRYPTION` | `php`, `framework` or `none` ([`CookieEncryption`]) | `php` |
    /// | `PHP_SESSION_LIFETIME` | `session.lifetime`, minutes | `120` |
    /// | `PHP_SESSION_EXPIRY_MARGIN` | seconds left to PHP before expiry | `5` |
    /// | `PHP_SESSION_ENCRYPT` | `session.encrypt` | `false` |
    /// | `PHP_SESSION_SERIALIZATION` | `session.serialization`: `php` or `json` | `php` |
    /// | `PHP_SESSION_GUARD` | auth guard | `web` |
    /// | `PHP_SESSION_GUARD_CLASS` | guard class | `Illuminate\Auth\SessionGuard` |
    /// | `PHP_APP_NAME` | the PHP application's `APP_NAME`, for Laravel's default names | `Laravel` |
    ///
    /// The key itself (`APP_KEY`, `APP_PREVIOUS_KEYS`, `APP_CIPHER`) is Laravel Rust's own: set the
    /// same values as in the PHP application.
    ///
    /// # Errors
    ///
    /// Fails when a variable holds a value the setting cannot take.
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_vars(|name| std::env::var(name).ok().filter(|v| !v.trim().is_empty()))
    }

    /// [`from_env`](Self::from_env) with another source of variables, e.g. a map in tests.
    ///
    /// # Errors
    ///
    /// Fails when a variable holds a value the setting cannot take.
    pub fn from_vars(var: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let app_name = var("PHP_APP_NAME").unwrap_or_else(|| "Laravel".into());
        let connection = var("PHP_SESSION_CONNECTION");

        let driver = match var("PHP_SESSION_DRIVER").as_deref().map(str::trim) {
            None | Some("database") => Driver::Database {
                connection,
                table: var("PHP_SESSION_TABLE").unwrap_or_else(|| "sessions".into()),
            },
            Some("redis") => Driver::Redis {
                connection: connection.unwrap_or_else(|| "default".into()),
                prefix: var("PHP_SESSION_REDIS_PREFIX")
                    .unwrap_or_else(|| default_redis_prefix(&app_name)),
                serialized: parse_bool(&var, "PHP_SESSION_REDIS_SERIALIZED")?.unwrap_or(true),
            },
            Some("file") => Driver::File {
                path: var("PHP_SESSION_FILES")
                    .ok_or_else(|| ConfigError {
                        variable: "PHP_SESSION_FILES",
                        message: "the file driver needs the PHP application's session folder"
                            .into(),
                    })?
                    .into(),
            },
            Some(other) => {
                return Err(ConfigError {
                    variable: "PHP_SESSION_DRIVER",
                    message: format!("`{other}` is not supported: use database, redis or file"),
                });
            }
        };

        let mut config = Self::new(driver)
            .cookie(var("PHP_SESSION_COOKIE").unwrap_or_else(|| default_cookie_name(&app_name)));
        if let Some(value) = var("PHP_SESSION_COOKIE_ENCRYPTION") {
            config.cookie_encryption = match value.trim() {
                "php" => CookieEncryption::Php,
                "framework" => CookieEncryption::DecryptedByFramework,
                "none" => CookieEncryption::None,
                other => {
                    return Err(ConfigError {
                        variable: "PHP_SESSION_COOKIE_ENCRYPTION",
                        message: format!("`{other}` is not one of php, framework, none"),
                    });
                }
            };
        }
        if let Some(minutes) = parse_number(&var, "PHP_SESSION_LIFETIME")? {
            config = config.lifetime_minutes(minutes);
        }
        if let Some(seconds) = parse_number(&var, "PHP_SESSION_EXPIRY_MARGIN")? {
            config = config.expiry_margin(Duration::from_secs(seconds));
        }
        if let Some(encrypt) = parse_bool(&var, "PHP_SESSION_ENCRYPT")? {
            config = config.encrypt(encrypt);
        }
        if let Some(value) = var("PHP_SESSION_SERIALIZATION") {
            config = config.serialization(match value.trim() {
                "php" => Serialization::Php,
                "json" => Serialization::Json,
                other => {
                    return Err(ConfigError {
                        variable: "PHP_SESSION_SERIALIZATION",
                        message: format!("`{other}` is not php or json"),
                    });
                }
            });
        }
        if let Some(guard) = var("PHP_SESSION_GUARD") {
            config = config.guard(guard.trim());
        }
        if let Some(class) = var("PHP_SESSION_GUARD_CLASS") {
            config = config.guard_class(class.trim());
        }
        config.cookie_options = cookie_options_from_vars(&var)?;
        Ok(config)
    }
}

/// Laravel's `env()` reads `null` and `(null)` as null; config/session.php then has no value.
fn not_null(value: Option<String>) -> Option<String> {
    value.filter(|v| !matches!(v.trim().to_ascii_lowercase().as_str(), "null" | "(null)"))
}

fn cookie_options_from_vars(
    var: &impl Fn(&str) -> Option<String>,
) -> Result<CookieOptions, ConfigError> {
    let mut options = CookieOptions::default();
    if let Some(path) = not_null(var("PHP_SESSION_PATH")) {
        path.trim().clone_into(&mut options.path);
    }
    options.domain = not_null(var("PHP_SESSION_DOMAIN")).map(|d| d.trim().to_owned());
    options.secure = parse_bool(var, "PHP_SESSION_SECURE_COOKIE")?;
    if let Some(http_only) = parse_bool(var, "PHP_SESSION_HTTP_ONLY")? {
        options.http_only = http_only;
    }
    if let Some(value) = var("PHP_SESSION_SAME_SITE") {
        // Symfony stores the attribute in lower case.
        options.same_site = match value.trim().to_ascii_lowercase().as_str() {
            "null" | "(null)" => None,
            same_site @ ("lax" | "strict" | "none") => Some(same_site.to_owned()),
            other => {
                return Err(ConfigError {
                    variable: "PHP_SESSION_SAME_SITE",
                    message: format!("`{other}` is not lax, strict, none or null"),
                });
            }
        };
    }
    if let Some(partitioned) = parse_bool(var, "PHP_SESSION_PARTITIONED_COOKIE")? {
        options.partitioned = partitioned;
    }
    if let Some(on_close) = parse_bool(var, "PHP_SESSION_EXPIRE_ON_CLOSE")? {
        options.expire_on_close = on_close;
    }
    if let Some(xsrf) = parse_bool(var, "PHP_SESSION_XSRF_COOKIE")? {
        options.xsrf_cookie = xsrf;
    }
    Ok(options)
}

fn parse_number(
    var: &impl Fn(&str) -> Option<String>,
    variable: &'static str,
) -> Result<Option<u64>, ConfigError> {
    var(variable)
        .map(|v| {
            v.trim().parse().map_err(|_| ConfigError {
                variable,
                message: format!("`{v}` is not a whole number"),
            })
        })
        .transpose()
}

/// Laravel's `env()` booleans: `true`/`(true)`, `false`/`(false)`, plus `1` and `0`.
fn parse_bool(
    var: &impl Fn(&str) -> Option<String>,
    variable: &'static str,
) -> Result<Option<bool>, ConfigError> {
    not_null(var(variable))
        .map(|v| match v.trim().to_ascii_lowercase().as_str() {
            "true" | "(true)" | "1" => Ok(true),
            "false" | "(false)" | "0" => Ok(false),
            other => Err(ConfigError {
                variable,
                message: format!("`{other}` is not true or false"),
            }),
        })
        .transpose()
}

/// Laravel's default session cookie name: `Str::snake(APP_NAME) . '_session'`, e.g.
/// `laravel_session` for `Laravel` and `dev_sense_session` for `DevSense`.
pub fn default_cookie_name(app_name: &str) -> String {
    format!("{}_session", snake(app_name))
}

/// Laravel's default Redis key prefix of the `redis` session driver: the Redis connection prefix
/// `Str::slug(APP_NAME) . '-database-'` followed by the cache prefix `Str::slug(APP_NAME) . '-cache-'`.
pub fn default_redis_prefix(app_name: &str) -> String {
    let slug = slug(app_name);
    format!("{slug}-database-{slug}-cache-")
}

/// `Str::snake()`: words joined into one, an underscore before each capital, all lower case.
fn snake(value: &str) -> String {
    // ctype_lower(): only a-z, returned as it is.
    if !value.is_empty() && value.bytes().all(|b| b.is_ascii_lowercase()) {
        return value.to_owned();
    }
    // ucwords(), then remove the whitespace, then `_` before every capital that follows a char.
    let words: String = value
        .split_whitespace()
        .map(|word| {
            let mut chars = word.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(chars).collect::<String>()
            })
        })
        .collect();
    let mut out = String::with_capacity(words.len() + 4);
    for (i, c) in words.chars().enumerate() {
        if i > 0 && c.is_uppercase() {
            out.push('_');
        }
        out.extend(c.to_lowercase());
    }
    out
}

/// `Str::slug()` for ASCII names: lower case, every run of other characters becomes `-`.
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
    fn laravel_default_names() {
        assert_eq!(default_cookie_name("Laravel"), "laravel_session");
        assert_eq!(default_cookie_name("DevSense"), "dev_sense_session");
        assert_eq!(default_cookie_name("My App"), "my_app_session");
        assert_eq!(default_cookie_name("shop"), "shop_session");
        assert_eq!(default_cookie_name("shop app"), "shop_app_session");
        assert_eq!(
            default_redis_prefix("Laravel"),
            "laravel-database-laravel-cache-"
        );
        assert_eq!(
            default_redis_prefix("My App!"),
            "my-app-database-my-app-cache-"
        );
    }

    #[test]
    fn defaults_without_variables() {
        let config = PhpSessionConfig::from_vars(vars(&[])).unwrap();
        assert_eq!(config, PhpSessionConfig::new(Driver::database()));
        assert_eq!(config.cookie_name(), "laravel_session");
    }

    #[test]
    fn reads_every_variable() {
        let config = PhpSessionConfig::from_vars(vars(&[
            ("PHP_APP_NAME", "DevSense"),
            ("PHP_SESSION_DRIVER", "redis"),
            ("PHP_SESSION_CONNECTION", "cache"),
            ("PHP_SESSION_REDIS_SERIALIZED", "false"),
            ("PHP_SESSION_COOKIE_ENCRYPTION", "framework"),
            ("PHP_SESSION_LIFETIME", "240"),
            ("PHP_SESSION_EXPIRY_MARGIN", "0"),
            ("PHP_SESSION_ENCRYPT", "true"),
            ("PHP_SESSION_SERIALIZATION", "json"),
            ("PHP_SESSION_GUARD", "admin"),
            ("PHP_SESSION_GUARD_CLASS", "App\\Auth\\Guard"),
        ]))
        .unwrap();
        let expected = PhpSessionConfig::new(Driver::Redis {
            connection: "cache".into(),
            prefix: "devsense-database-devsense-cache-".into(),
            serialized: false,
        })
        .cookie("dev_sense_session")
        .cookie_encryption(CookieEncryption::DecryptedByFramework)
        .lifetime_minutes(240)
        .expiry_margin(Duration::ZERO)
        .encrypt(true)
        .serialization(Serialization::Json)
        .guard("admin")
        .guard_class("App\\Auth\\Guard");
        assert_eq!(config, expected);
    }

    #[test]
    fn rejects_values_it_cannot_use() {
        for (name, value) in [
            ("PHP_SESSION_DRIVER", "memcached"),
            ("PHP_SESSION_LIFETIME", "two hours"),
            ("PHP_SESSION_ENCRYPT", "yes"),
            ("PHP_SESSION_SERIALIZATION", "igbinary"),
            ("PHP_SESSION_COOKIE_ENCRYPTION", "maybe"),
        ] {
            let error = PhpSessionConfig::from_vars(vars(&[(name, value)])).unwrap_err();
            assert_eq!(error.variable, name);
        }
        let error =
            PhpSessionConfig::from_vars(vars(&[("PHP_SESSION_DRIVER", "file")])).unwrap_err();
        assert_eq!(error.variable, "PHP_SESSION_FILES");
        let error =
            PhpSessionConfig::from_vars(vars(&[("PHP_SESSION_SAME_SITE", "loose")])).unwrap_err();
        assert_eq!(error.variable, "PHP_SESSION_SAME_SITE");
    }

    #[test]
    fn reads_the_cookie_attributes() {
        let config = PhpSessionConfig::from_vars(vars(&[
            ("PHP_SESSION_PATH", "/app"),
            ("PHP_SESSION_DOMAIN", ".example.com"),
            ("PHP_SESSION_SECURE_COOKIE", "true"),
            ("PHP_SESSION_HTTP_ONLY", "false"),
            ("PHP_SESSION_SAME_SITE", "Strict"),
            ("PHP_SESSION_PARTITIONED_COOKIE", "true"),
            ("PHP_SESSION_EXPIRE_ON_CLOSE", "true"),
            ("PHP_SESSION_XSRF_COOKIE", "false"),
        ]))
        .unwrap();
        assert_eq!(
            config.cookie_attributes(),
            &CookieOptions {
                path: "/app".into(),
                domain: Some(".example.com".into()),
                secure: Some(true),
                http_only: false,
                same_site: Some("strict".into()),
                partitioned: true,
                expire_on_close: true,
                xsrf_cookie: false,
            }
        );
        // Laravel's env() reads "null" as no value.
        let config = PhpSessionConfig::from_vars(vars(&[
            ("PHP_SESSION_DOMAIN", "null"),
            ("PHP_SESSION_SECURE_COOKIE", "(null)"),
            ("PHP_SESSION_SAME_SITE", "null"),
        ]))
        .unwrap();
        let options = config.cookie_attributes();
        assert_eq!(
            (
                options.domain.as_deref(),
                options.secure,
                options.same_site.as_deref()
            ),
            (None, None, None)
        );
    }
}
