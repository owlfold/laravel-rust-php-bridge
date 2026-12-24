# Changelog

## 0.4.0 — unreleased

- Laravel Rust 0.5 (`laravel-rust` `0.5`) and `owlfold-laravel-php-session` 0.5. Laravel Rust is part of this crate's API (`db`, `redis`), so this is a new minor version; the code did not change. The crate only reads, so the new retry of a query after a lost connection cannot apply anything twice.

## 0.3.0 — 2026-12-17

- Laravel Rust 0.4 (`laravel-rust` `0.4`) and `owlfold-laravel-php-session` 0.4. Laravel Rust is part of this crate's API (`db`, `redis`), so this is a new minor version; the code did not change.

## 0.2.0 — 2026-12-13

- Laravel Rust 0.3 (`laravel-rust` `0.3`) and `owlfold-laravel-php-session` 0.3. Laravel Rust is part of this crate's API, so this is a new minor version; the code did not change.

## 0.1.1 — 2026-12-08

- Works with `owlfold-laravel-php-session` 0.1 and 0.2 (`>=0.1, <0.3`), so an application that uses php-session 0.2 does not pull a second copy of it.

## 0.1.0 — 2026-12-07

First release.

- `PhpCache::get`, `has` and `get_stored` for Laravel Rust 0.2.
- PHP's `redis` and `database` cache stores (features of the same names), with Laravel's key prefixes and the base64 values `DatabaseStore` writes on PostgreSQL and SQLite.
- `PhpCacheConfig::from_env` with `PHP_CACHE_*` variables and Laravel's default prefixes.
- Plain functions without Laravel Rust: `decode`, `decode_raw`, `is_numeric`.
