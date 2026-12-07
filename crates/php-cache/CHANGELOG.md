# Changelog

## 0.1.0 — unreleased

First release.

- `PhpCache::get`, `has` and `get_stored` for Laravel Rust 0.2.
- PHP's `redis` and `database` cache stores (features of the same names), with Laravel's key prefixes and the base64 values `DatabaseStore` writes on PostgreSQL and SQLite.
- `PhpCacheConfig::from_env` with `PHP_CACHE_*` variables and Laravel's default prefixes.
- Plain functions without Laravel Rust: `decode`, `decode_raw`, `is_numeric`.
