# owlfold-laravel-php-session

Read a **PHP Laravel** session from **[Laravel Rust](https://laravel.com/rust/docs)** — and, for guests, start and write one exactly as PHP does.

When a Laravel Rust service runs next to a PHP Laravel application on the same domain, a signed-in user's browser sends both of them PHP's session cookie. This crate reads that session exactly the way PHP does, so the Rust side knows who is signed in without a second login and without asking PHP:

1. decrypts the session cookie with the shared `APP_KEY` (AES-128/256, CBC or GCM, previous keys included);
2. reads the session from PHP's driver: `database`, `redis` or `file`;
3. decrypts it when `session.encrypt` is on and reads PHP's `serialize()` format or JSON;
4. gives you the signed-in user, the CSRF token, any session value, and the checks PHP's `AuthenticateSession` and remember-me cookie make.

Since 0.2 it can also do for a guest what PHP's `StartSession` middleware does on every page: start a session (or take the visitor's), store it in PHP's store, and send the same encrypted `XSRF-TOKEN` and session cookies. A page drawn by Rust can then carry a CSRF token PHP accepts on the next `POST` — see [Starting a guest's session](#starting-a-guests-session).

Signing in and out, remember-me logins and regenerating the session id stay with PHP. Whenever PHP itself would not find a session, you get `None`.

This is a community package. It is not part of Laravel and is not maintained by the Laravel team.

## Installation

```toml
[dependencies]
owlfold-laravel-php-session = { version = "0.7", features = ["database"] }
```

Enable the feature of the driver your PHP application uses:

| Feature | PHP driver | Needs |
|---|---|---|
| `database` | `database` (the default since Laravel 11) | a database backend in your own `laravel-rust` dependency: `database-postgres`, `database-mysql` or `database-sqlite` |
| `redis` | `redis` | `redis` in your own `laravel-rust` dependency |
| `file` | `file` | read access to PHP's `storage/framework/sessions` |

`laravel` (on by default) adds `PhpSession::from_request`, `load`, `start` and `save`. Without it, the crate is a set of plain functions: decrypt and encrypt a cookie, decode and encode session data, read and write PHP's `serialize()` format, write `Set-Cookie` headers.

Requires Laravel Rust 0.7 and Rust 1.99. The minor version is the same as Laravel Rust's; there is none for 0.6 (for Laravel Rust 0.5 use php-session 0.5; for 0.4, php-session 0.4; for 0.3, php-session 0.3; for 0.2, php-session 0.2). Tested against sessions made by PHP Laravel 13.45.

## Usage

```rust
use laravel::prelude::*;
use owlfold_laravel_php_session::{PhpSession, PhpSessionConfig};

async fn account(request: Request) -> laravel::Result<Response> {
    let config = PhpSessionConfig::from_env()?;
    let Some(session) = PhpSession::from_request(&request, &config).await? else {
        return Ok(StatusCode::UNAUTHORIZED.into_response());
    };
    match session.user_id() {
        Some(user) => Ok(format!("Signed in as user {user}").into_response()),
        None => Ok(StatusCode::UNAUTHORIZED.into_response()),
    }
}
```

Read the configuration once (at startup, or in a `OnceLock`) rather than on every request.

What a `PhpSession` gives you:

| Method | PHP |
|---|---|
| `user_id()` | `Auth::id()` of the configured guard: `UserId::Int(42)`, or `UserId::String(..)` for UUID/ULID keys |
| `user_id_for("admin")` | `Auth::guard('admin')->id()` |
| `token()` | `csrf_token()` (`_token`) |
| `previous_url()` | `url()->previous()` (`_previous.url`) |
| `get("cart")`, `all()` | `session('cart')`, `session()->all()`, as `serde_json::Value` |
| `password_hash_matches(hash, app_key)` | the check of the `AuthenticateSession` middleware |

The signed-in user is only an id. Load the user from your own database as you would anywhere else.

### When PHP uses `AuthenticateSession`

PHP's `AuthenticateSession` middleware logs a session out when the user's password changed elsewhere. If your PHP routes use it, check it too:

```rust
let password = /* the user's `password` column */;
match session.password_hash_matches(&password, &std::env::var("PHP_APP_KEY")?) {
    Some(false) => { /* PHP would log this session out: treat it as signed out */ }
    _ => { /* Some(true): same password; None: no hash stored yet */ }
}
```

`app_key` is PHP's `APP_KEY` exactly as written, with its `base64:` prefix.

### The remember-me cookie

`recaller_name("web", DEFAULT_GUARD_CLASS)` is the cookie's name; `decrypt_cookie` and `Recaller::parse` read it into the user id, the remember token and the password hash. It proves nothing by itself: PHP signs the user in only when the token matches the user's `remember_token` column. This crate does not sign anyone in; it gives you the parts if you want to repeat PHP's check.

## Starting a guest's session

A page PHP draws for a guest starts a session: a new id, a `_token` for the forms, `_previous.url`, a row in `sessions`, and two cookies (`XSRF-TOKEN`, then the session cookie). To draw such a page in Rust and still let the forms on it post to PHP, do the same:

```rust
use laravel::prelude::*;
use owlfold_laravel_php_session::{PhpSession, PhpSessionConfig, Started};

async fn page(request: Request) -> laravel::Result<Response> {
    let config = PhpSessionConfig::from_env()?;
    let mut session = match PhpSession::start(&request, &config).await? {
        // No session cookie: a new session. Or the visitor's own, stored session.
        Started::New(session) | Started::Stored(session) => session,
        // A cookie that leads to no session Rust can read: let PHP answer.
        Started::Unusable => return Ok(StatusCode::SERVICE_UNAVAILABLE.into_response()),
    };
    if session.user_id().is_some() || session.has_flash_data() {
        // Not a plain guest: let PHP answer.
        return Ok(StatusCode::SERVICE_UNAVAILABLE.into_response());
    }
    let html = format!(r#"<input type="hidden" name="_token" value="{}">"#, session.token().unwrap_or(""));

    // StartSession::storeCurrentUrl(), then Store::save().
    session.set_previous(&request.full_url(), Some("page"));
    if !session.save(&request, &config).await? {
        // Another request changed the session meanwhile: let PHP answer this one.
        return Ok(StatusCode::SERVICE_UNAVAILABLE.into_response());
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs() as i64;
    let mut response = html.into_response();
    for cookie in session.cookie_headers(&config, request.encrypter()?, request.is_secure(), now)? {
        response.headers_mut().append("set-cookie", cookie.parse()?);
    }
    Ok(response)
}
```

What it does, as PHP does it:

| Step | PHP | Here |
|---|---|---|
| session id, CSRF token | `Str::random(40)` | 40 letters and digits from the operating system's CSPRNG (`random_token`) |
| previous URL | `storeCurrentUrl()`: `_previous.url`, `_previous.route` | `set_previous(url, route)` |
| flash data | `ageFlashData()` | `save` runs `age_flash_data` |
| data | `json_encode()` (PHP's default escaping) or `serialize()`, then `encrypt()` with `session.encrypt` | `encode_data` |
| `database` | `payload` (base64), `last_activity`, `user_id`, `ip_address`, `user_agent` (500 characters) | the same columns |
| `redis` | `SETEX prefix.id lifetime serialize(data)` | the same key, value and TTL |
| `file` | the file `<id>` | the same file |
| cookies | `XSRF-TOKEN` (not `httponly`), then the session cookie, both encrypted by `EncryptCookies`, written by Symfony | `cookie_headers`, byte for byte (only the random IV differs) |

Where it is stricter than PHP, so a Rust page never overwrites what PHP wrote:

- **A new session** is inserted only where its id is free. PHP would update an existing row with the same id; with 40 random characters that does not happen, and if it did, `save` fails.
- **A stored session** is written only if it still holds exactly what it held when it was loaded: the `UPDATE` compares `payload`, Redis compares and sets in one Lua script, the file is compared just before it is written. If another request (a sign-in, a form) changed it meanwhile, nothing is written and `save` returns `false`: answer that request from PHP rather than send this session's cookie.
- **A cookie that does not lead to a readable session** (another key, another cookie's MAC, an expired or missing row) is `Started::Unusable`. PHP would start an empty session there, sometimes under the same id; this crate leaves that to PHP.

The cookies' attributes come from the `PHP_SESSION_*` cookie variables below. When `session.secure` is not set, PHP (Symfony) marks the cookies `secure` exactly when the request came over HTTPS: pass `request.is_secure()`, and trust your proxy as PHP does so both agree.

`tests/fixtures/accept.php` has PHP Laravel itself read a session this crate started (the cookies through Symfony and `EncryptCookies`, the data through Laravel's `Store`):

```console
$ cargo run --example guest_session | php tests/fixtures/accept.php /path/to/laravel-app/vendor/autoload.php
accepted
```

## Configuration

Every setting of PHP's `config/session.php` that changes how a session is stored has a counterpart. Set it in code:

```rust
use owlfold_laravel_php_session::{CookieEncryption, Driver, PhpSessionConfig, Serialization};

let config = PhpSessionConfig::new(Driver::redis("cache", "myapp-database-myapp-cache-"))
    .cookie("myapp_session")
    .serialization(Serialization::Json)
    .encrypt(true)
    .lifetime_minutes(240)
    .guard("web");
```

or in the environment with `PhpSessionConfig::from_env()` (Laravel Rust loads `.env` into the environment). The variables start with `PHP_SESSION_`, so they never collide with the `SESSION_*` variables Laravel Rust reads for its own sessions. Copy the values from the PHP application's `.env` and `config/session.php`:

| Variable | PHP setting | PHP default | Notes |
|---|---|---|---|
| `PHP_APP_NAME` | `APP_NAME` | `Laravel` | Only used for Laravel's default names below |
| `PHP_SESSION_DRIVER` | `session.driver` (`SESSION_DRIVER`) | `database` | `database`, `redis` or `file` |
| `PHP_SESSION_CONNECTION` | `session.connection` (`SESSION_CONNECTION`) | default connection | A **Laravel Rust** connection name (see below) |
| `PHP_SESSION_TABLE` | `session.table` (`SESSION_TABLE`) | `sessions` | `database` driver |
| `PHP_SESSION_REDIS_PREFIX` | Redis key prefix | `{slug}-database-{slug}-cache-` | `redis` driver, see below |
| `PHP_SESSION_REDIS_SERIALIZED` | — | `true` | `false` only if phpredis has its own serializer |
| `PHP_SESSION_FILES` | `session.files` | `storage/framework/sessions` | `file` driver, absolute path, required |
| `PHP_SESSION_COOKIE` | `session.cookie` (`SESSION_COOKIE`) | `Str::snake(APP_NAME).'_session'` | e.g. `laravel_session` |
| `PHP_SESSION_COOKIE_ENCRYPTION` | `EncryptCookies` | `php` | `php`, `framework` or `none`, see below |
| `PHP_SESSION_LIFETIME` | `session.lifetime` (`SESSION_LIFETIME`) | `120` | minutes |
| `PHP_SESSION_EXPIRY_MARGIN` | — | `5` | seconds; see below |
| `PHP_SESSION_ENCRYPT` | `session.encrypt` (`SESSION_ENCRYPT`) | `false` | |
| `PHP_SESSION_SERIALIZATION` | `session.serialization` | `php` | `php` or `json` |
| `PHP_SESSION_GUARD` | the auth guard | `web` | |
| `PHP_SESSION_GUARD_CLASS` | the guard's class | `Illuminate\Auth\SessionGuard` | only for a custom guard class |
| `PHP_SESSION_PATH` | `session.path` (`SESSION_PATH`) | `/` | cookies you send (0.2) |
| `PHP_SESSION_DOMAIN` | `session.domain` (`SESSION_DOMAIN`) | none | cookies you send |
| `PHP_SESSION_SECURE_COOKIE` | `session.secure` (`SESSION_SECURE_COOKIE`) | not set: from the request | cookies you send |
| `PHP_SESSION_HTTP_ONLY` | `session.http_only` (`SESSION_HTTP_ONLY`) | `true` | the session cookie |
| `PHP_SESSION_SAME_SITE` | `session.same_site` (`SESSION_SAME_SITE`) | `lax` | `lax`, `strict`, `none` or `null` |
| `PHP_SESSION_PARTITIONED_COOKIE` | `session.partitioned` | `false` | cookies you send |
| `PHP_SESSION_EXPIRE_ON_CLOSE` | `session.expire_on_close` | `false` | the session cookie |
| `PHP_SESSION_XSRF_COOKIE` | the CSRF middleware's `XSRF-TOKEN` cookie | `true` | `false` if PHP does not send it |

The key is Laravel Rust's own: set `APP_KEY`, and `APP_PREVIOUS_KEYS` and `APP_CIPHER` if PHP has them, **to the same values as in the PHP application**.

The cookie attributes (`path`, `domain`, `secure`, `http_only`, `same_site`, `partitioned`, `expire_on_close`) only matter for the cookies you send with `cookie_headers`; reading does not need them. `lottery` (PHP's garbage collection of old sessions) is left to PHP.

### The cookie: `PHP_SESSION_COOKIE_ENCRYPTION`

- **`php`** (default): the cookie arrives as PHP's `EncryptCookies` wrote it, and this crate decrypts it. Use this for routes **outside** Laravel Rust's `web` middleware group.
- **`framework`**: routes **in** the `web` group, where Laravel Rust's own `EncryptCookies` has already decrypted and checked every cookie with the same key.
- **`none`**: the PHP application lists the session cookie in `EncryptCookies::except`.

### Redis: connection and prefix

PHP reads `{prefix}{session id}` from the Redis connection `session.connection` (its `default` connection when that is empty), and stores the value with `serialize()`. Two things must match:

- **The connection.** `PHP_SESSION_CONNECTION` names a Laravel Rust connection: `default` uses `REDIS_URL` and `REDIS_DB`, `cache` uses `REDIS_CACHE_DB`. Pick the one pointing at the same Redis database PHP's session connection uses (PHP's `default` connection is database `REDIS_DB`, 0 unless set).
- **The prefix.** PHP's Redis connection prefix (`REDIS_PREFIX`, by default `Str::slug(APP_NAME).'-database-'`) followed by `session.prefix`, or by the cache prefix (`CACHE_PREFIX`, by default `Str::slug(APP_NAME).'-cache-'`) when `session.prefix` is not set. Laravel joins them with **nothing** in between.

When in doubt, look at the key on the server:

```console
$ redis-cli -n 0 --scan --count 1000 | head
laravel-database-laravel-cache-9fOq4yTZ0pPDb8Fz0sQ3hwTt6uJxXo1R2c4hD7Pk
```

Everything before the 40-character session id is the prefix.

### Expiry: `PHP_SESSION_EXPIRY_MARGIN`

PHP drops a database or file session once it is older than the lifetime. This crate treats a session as gone a few seconds earlier, so servers whose clocks are a little apart can never make Rust accept a session PHP has just expired. Redis expires keys by itself, so the margin does not apply to it. Set `0` to follow PHP to the second.

## How the data is read

- **`database`:** the row `id = <session id>` with `last_activity` within the lifetime; `payload` is base64 of the session data.
- **`redis`:** the key, whose value is `serialize(<session data>)`.
- **`file`:** the file `<session id>` in the folder, if modified within the lifetime.
- **`encrypt`:** the data is `encrypt(<session data>)`; a value that does not decrypt is an empty session in PHP and `None` here.
- **`serialization`:** JSON, or PHP's `serialize()` format, read by `owlfold_laravel_php_session::unserialize` into JSON the way `json_encode()` would show the same data. No PHP class is ever instantiated: objects become JSON objects with their class under `"__class"` (the validation errors bag is `{"__class": "Illuminate\\Support\\ViewErrorBag", "bags": …}`).

## Not supported

- The `cookie`, `memcached`, `dynamodb`, `apc` and `array` drivers.
- Signing a user in or out, regenerating or invalidating a session, PHP's garbage collection of old sessions.
- Writing a session whose data holds PHP objects (read from `serialize()` data, such as the validation errors bag): `save` fails rather than lose them.
- PHP's `serialize()` references (`r:`/`R:`) are read as `null`; Laravel's own session data does not use them.

## Security notes

- The session id is the user's credential. This crate never logs it, and writes it only into PHP's store and the encrypted session cookie.
- New session ids and CSRF tokens come from the operating system's CSPRNG (40 characters of 62, about 238 bits), never from a seeded generator; if it fails, nothing is started.
- A cookie that does not decrypt, carries another cookie's MAC, or names no stored session is never turned into a new session under that id (no session fixation through a chosen id).
- A stored session is only written over if nobody changed it since it was read, so a Rust page cannot undo a sign-in or a form PHP handled meanwhile.
- A cookie is accepted only when it decrypts with your keys **and** carries the MAC of the session cookie's name, as in PHP. With `framework`, Laravel Rust's `EncryptCookies` has made that check.
- An id that is not 40 letters and digits is rejected before any store is touched, so it cannot reach a file path or a query.
- PHP `serialize()` data is parsed as data only, with a nesting limit and lengths checked against the input.

## Testing

The tests read fixtures made by PHP Laravel itself (`tests/fixtures/make.php`, throwaway keys): cookies encrypted with AES-256-CBC and AES-256-GCM, session data in both serializations, base64 database payloads, Redis values, encrypted session data, and remember-me cookies. `tests/fixtures/make-writing.php` adds what PHP writes: `json_encode()` and `serialize()` of tricky session data, the database and Redis values, and Symfony's `Set-Cookie` headers. To make them with your own Laravel version:

```console
$ php tests/fixtures/make.php /path/to/laravel-app/vendor/autoload.php > tests/fixtures/laravel.json
$ php tests/fixtures/make-writing.php /path/to/laravel-app/vendor/autoload.php > tests/fixtures/writing.json
$ cargo test --features file
$ cargo run --example guest_session | php tests/fixtures/accept.php /path/to/laravel-app/vendor/autoload.php
```

## License

MIT. See [LICENSE.md](https://github.com/owlfold/laravel-rust-php-bridge/blob/main/LICENSE.md).
