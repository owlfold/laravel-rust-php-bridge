# Laravel Rust PHP bridge

Crates for running a [Laravel Rust](https://laravel.com/rust/docs) service **next to a PHP Laravel application**: on the same domain, with the same `APP_KEY` and the same stores, so you can move an application to Rust one route at a time.

We built them while moving [DevSense](https://devsense.work), a live PHP Laravel site, to Laravel Rust. They run in production next to the PHP application, and their tests check against what PHP Laravel actually writes.

These are community packages. They are not part of Laravel and are not maintained by the Laravel team.

## Crates

| Crate | What it does | Status |
|---|---|---|
| [`owlfold-laravel-php-session`](crates/php-session) | Read a PHP Laravel session: the encrypted cookie, the `database`, `redis` or `file` store, PHP's `serialize()` format, the signed-in user; start and write a guest's session as PHP does | [crates.io](https://crates.io/crates/owlfold-laravel-php-session) |
| [`owlfold-laravel-php-cache`](crates/php-cache) | Read values PHP put in its cache: the `redis` and `database` stores, Laravel's key prefixes, `serialize()` | 0.1.0, not published yet |

More will follow as we move further: Markdown rendered byte for byte as `league/commonmark` does.

Looking for Laravel's `lang/*.php` translations in Laravel Rust (`__()`, `trans_choice()`)? That one is useful to any Laravel Rust application, so it lives in its own repository: [owlfold/laravel-rust-lang](https://github.com/owlfold/laravel-rust-lang).

## Why a separate set of crates

Laravel Rust is a framework for Rust applications first. Running it next to an existing PHP Laravel application is one use case among many, so the tools for that live here. When a feature makes sense for the framework itself, we propose it upstream as well.

## Development

```console
$ cargo test --workspace --no-default-features
$ cargo test -p owlfold-laravel-php-session --features "database redis file laravel/database-sqlite"
```

Fixtures under `tests/fixtures` are made by PHP Laravel itself (see each crate's README), so the tests check against what PHP really writes.

## License

MIT. See [LICENSE.md](LICENSE.md).
