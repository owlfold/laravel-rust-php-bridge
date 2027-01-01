# Changelog

## 0.7.0 — 2027-01-02

- Laravel Rust 0.7 (`laravel-rust` and `laravel-rust-core` `0.7`). Laravel Rust is part of this crate's API (`Request`, `db`, `redis`), and a crate built for 0.5 cannot take a 0.7 `Request`, so a new minor version; the code did not change. There is no release for Laravel Rust 0.6: from 0.5 go to 0.7.
- None of the breaking changes of Laravel Rust 0.6 and 0.7 touch it. Its login throttling, two-factor authentication, API tokens and the way its own `sessions` store binds `user_id` belong to Laravel Rust's own sessions; this crate reads and writes PHP's with its own queries.
- Since Laravel Rust 0.7 `.env` is in the process environment before the application is built, so `PhpSessionConfig::from_env` also works in a service provider or a middleware closure, not only once the application runs.

## 0.5.0 — 2026-12-24

- Laravel Rust 0.5 (`laravel-rust` and `laravel-rust-core` `0.5`). Laravel Rust is part of this crate's API (`Request`, `db`, `redis`), and a crate built for 0.4 cannot take a 0.5 `Request`, so 0.5 of Laravel Rust means 0.5 of this crate; the code did not change. None of 0.5's breaking changes (`Option` from a queue dispatch, `retry_on_lost_connection` removed, `locale` in `config::app::App`) touch it.
- Laravel Rust 0.5 runs a query outside a transaction once more when the connection drops, writes too. `PhpSession::save` is safe with that: a new session is inserted under its random primary key, so a second insert is an error, and a stored one is updated only while it still holds what it was loaded with, so a second update matches nothing and `save` returns `false` (answer from PHP, as for any session that changed meanwhile).

## 0.4.0 — 2026-12-17

- Laravel Rust 0.4 (`laravel-rust` and `laravel-rust-core` `0.4`). Laravel Rust is part of this crate's API (`Request`, `db`, `redis`), and a crate built for 0.3 cannot take a 0.4 `Request`, so 0.4 of Laravel Rust means 0.4 of this crate; the code did not change. None of 0.4's breaking changes (validation rule arrays, `load_where`, the lowercase `Ulid`, `TypesenseEngine`) touch it.
- The "remember me" change of Laravel Rust 0.4 (an expiry inside Laravel Rust's own remember cookie) does not apply: this crate reads PHP's `remember_web_…` cookie, whose format PHP decides.

## 0.3.0 — 2026-12-13

- Laravel Rust 0.3 (`laravel-rust` and `laravel-rust-core` `0.3`). Laravel Rust is part of this crate's API (`Request`, `db`, `redis`), so 0.3 of Laravel Rust means 0.3 of this crate; the code did not change. Laravel Rust 0.3 talks to the database through its own driver (no `sqlx`): the `database` driver's queries are the same SQL.

## 0.2.0 — 2026-12-08

Start and write a guest's session as PHP's `StartSession` middleware does, so a page drawn by Rust carries a CSRF token PHP accepts on the next `POST`.

- `PhpSession::start(&request, &config)`: `Started::New` (no session cookie: a new id and `_token`, 40 letters and digits each from the operating system's CSPRNG), `Started::Stored` (the visitor's session), or `Started::Unusable` (a cookie that leads to no readable session: leave the request to PHP).
- `PhpSession::fresh`, `put`, `forget`, `set_previous` (`_previous.url` and `_previous.route`), `has_flash_data`, `age_flash_data`, `is_stored`, `random_token`.
- `PhpSession::save(&request, &config)`: ages flash data and writes the session as PHP writes it — `database` (`payload`, `last_activity`, `user_id`, `ip_address`, `user_agent` cut to 500 characters), `redis` (`serialize()`d value, the lifetime as TTL) and `file`. A new session is only inserted where its id is free; a stored one is only written if it still holds what it was loaded with (compared in the `UPDATE`, in one Lua script, or just before writing the file), and `save` returns `false` otherwise.
- `PhpSession::cookie_headers`: the `XSRF-TOKEN` and session `Set-Cookie` headers, encrypted as `EncryptCookies` does and written byte for byte as Symfony's `Cookie::__toString()` (`expires`, `Max-Age`, `path`, `domain`, `secure` — from the request when `session.secure` is not set —, `httponly`, `samesite`, `partitioned`, `expire_on_close`).
- `PhpSession::encode_data`, `session::encode_database_payload`, `session::encode_cache_value`.
- New modules: `serialize` (`php_json_encode` with PHP's default escaping, `php_json_encode_with` and `JsonOptions` for `json_encode()` flags — `JsonOptions::BLADE` is Blade's `@json` —, `php_serialize`) and `set_cookie` (`SetCookie`, `http_date`, `rawurlencode`).
- `CookieOptions` and `PHP_SESSION_PATH`, `PHP_SESSION_DOMAIN`, `PHP_SESSION_SECURE_COOKIE`, `PHP_SESSION_HTTP_ONLY`, `PHP_SESSION_SAME_SITE`, `PHP_SESSION_PARTITIONED_COOKIE`, `PHP_SESSION_EXPIRE_ON_CLOSE`, `PHP_SESSION_XSRF_COOKIE`. `null` and `(null)` read as no value, as Laravel's `env()` reads them.
- `serde_json`'s `preserve_order`: session attributes keep PHP's order, so data written back is the data PHP would write.
- `owlfold-laravel-php-cache` accepts this crate in 0.1 or 0.2 (the `serialize()` reader is the same).
- `examples/guest_session.rs` and `tests/fixtures/accept.php`: PHP Laravel itself reads a session this crate started. `tests/fixtures/make-writing.php`: fixtures of what PHP writes.

## 0.1.0 — 2026-12-06

First release.

- `PhpSession::from_request` and `PhpSession::load` for Laravel Rust 0.2.
- PHP's `database`, `redis` and `file` session drivers (features of the same names).
- `session.encrypt`, `session.serialization` (`php` and `json`), custom cookie names, guards and guard classes.
- `PhpSessionConfig::from_env` with `PHP_SESSION_*` variables.
- The signed-in user (integer and string keys), the CSRF token, the previous URL.
- `AuthenticateSession`'s password check and the remember-me cookie's parts.
- A reader for PHP's `serialize()` format into `serde_json::Value`.
