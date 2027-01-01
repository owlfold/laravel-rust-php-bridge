# owlfold-laravel-php-cache

Read values a **PHP Laravel** application put in its cache, from **[Laravel Rust](https://laravel.com/rust/docs)**.

A Laravel Rust service running next to a PHP Laravel application often needs something PHP keeps in its cache: "this image is rendered", "this feature is switched on", a counter, a small array. Laravel Rust's own cache stores values as JSON, while PHP stores them with `serialize()` under its own key prefixes, so the two do not read each other's entries. This crate reads PHP's entries exactly the way PHP's `Cache::get()` does:

- **`redis` store**: the full key is the Redis connection prefix (`REDIS_PREFIX`) followed by the cache prefix (`CACHE_PREFIX`), with nothing between them; numbers are stored as they are, everything else with `serialize()`;
- **`database` store**: the `cache` table; a row past its `expiration` does not count; on PostgreSQL and SQLite a value with a NUL byte (an object with protected or private properties) is base64, and it is decoded the same way PHP does it.

Values arrive as `serde_json::Value`, the way PHP's `json_encode()` would see them. Objects stay data (`{"__class": "App\\Point", "x": 1}`); no PHP class is ever instantiated.

It only reads. Writing, locks, tags and the `file`, `memcached`, `dynamodb` stores stay with PHP.

This is a community package. It is not part of Laravel and is not maintained by the Laravel team.

## Installation

```toml
[dependencies]
owlfold-laravel-php-cache = { version = "0.7", features = ["redis"] }
```

| Feature | PHP store | Needs |
|---|---|---|
| `redis` | `redis` | `redis` in your own `laravel-rust` dependency |
| `database` | `database` (the default since Laravel 11) | a database backend in your own `laravel-rust` dependency: `database-postgres`, `database-mysql` or `database-sqlite` |

`laravel` (on by default) adds `PhpCache`. Without it, the crate is a set of plain functions: build the full key, decode a stored value, PHP's `is_numeric()`.

Requires Laravel Rust 0.7 and Rust 1.99. From 0.7 on the minor version is the same as Laravel Rust's (for Laravel Rust 0.5 use php-cache 0.4; for 0.4, php-cache 0.3; for 0.3, php-cache 0.2; for 0.2, php-cache 0.1). Tested against values written by PHP Laravel 13.45's own stores.

## Usage

```rust
use laravel::prelude::*;
use owlfold_laravel_php_cache::PhpCache;

async fn card(request: Request) -> laravel::Result<Response> {
    let cache = PhpCache::from_env()?;
    // PHP did Cache::put('og-card:ready:cards/42.jpg', true, now()->addDays(30)).
    if cache.get("og-card:ready:cards/42.jpg").await? != Some(serde_json::Value::Bool(true)) {
        // Not rendered by PHP yet: let PHP answer this request.
        return Ok(StatusCode::SERVICE_UNAVAILABLE.into_response());
    }
    Ok("ready".into_response())
}
```

- `get(key)` — what `Cache::get($key)` returns, or `None` for a missing, expired or `null` entry;
- `has(key)` — `Cache::has($key)`;
- `get_stored(key)` — the entry exactly as the store keeps it.

Build the settings in code instead of the environment:

```rust
use owlfold_laravel_php_cache::{PhpCache, PhpCacheConfig, Store};

let cache = PhpCache::new(PhpCacheConfig::new(Store::redis(), "myapp-database-myapp-cache-"));
```

## Settings

`PhpCacheConfig::from_env()` reads `PHP_CACHE_*` variables, so they cannot clash with Laravel Rust's own `CACHE_*` settings. Copy the values from the PHP application's `.env` and `config/cache.php`.

| Variable | PHP setting | Default |
|---|---|---|
| `PHP_CACHE_STORE` | `CACHE_STORE`: `redis` or `database` | `database` |
| `PHP_CACHE_PREFIX` | the whole key prefix: for `database` `CACHE_PREFIX`; for `redis` `REDIS_PREFIX` followed by `CACHE_PREFIX` | Laravel's default for `PHP_APP_NAME` |
| `PHP_CACHE_CONNECTION` | the store's connection | `cache` for Redis, the default connection for the database |
| `PHP_CACHE_TABLE` | `DB_CACHE_TABLE` | `cache` |
| `PHP_APP_NAME` | `APP_NAME` | `Laravel` |

An empty `PHP_CACHE_PREFIX=` means "no prefix". Laravel Rust's `cache` Redis connection uses `REDIS_CACHE_DB`, which is PHP's cache database (1) by default.

To check a key, look it up on the PHP side: `php artisan tinker --execute="dump(config('cache.prefix'))"` and, for Redis, `config('database.redis.options.prefix')`.

## What is compared with PHP

`tests/fixtures/make.php` writes values (booleans, numbers, strings, lists, maps, an object with private properties, an enum) through Laravel's own `RedisStore` and `DatabaseStore` (PostgreSQL and MySQL), and records what `Cache::get()` gives back. The tests read every one of them with this crate.

## License

MIT. See [LICENSE.md](https://github.com/owlfold/laravel-rust-php-bridge/blob/main/LICENSE.md).
