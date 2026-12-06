# Owlfold packages for Laravel Rust

Packages for [Laravel Rust](https://laravel.com/rust/docs) that we built while moving a live PHP Laravel application, [DevSense](https://devsense.work), to Rust one page at a time. They run in production next to the PHP application, and each one is tested against what PHP Laravel actually outputs.

These are community packages. They are not part of Laravel and are not maintained by the Laravel team.

## Packages

| Crate | What it does | Status |
|---|---|---|
| `owlfold-laravel-lang` | Laravel `lang/*.php` translations: `__()`, `trans_choice()` with plural rules, `:name` / `:Name` / `:NAME` replacements, fallback locale, MiniJinja functions | in preparation |
| [`owlfold-laravel-php-session`](crates/php-session) | Read a PHP Laravel session from Laravel Rust: the encrypted cookie, the `database`, `redis` or `file` store, PHP's `serialize()` format, the signed-in user | ready for review, not yet on crates.io |

Crates are published to [crates.io](https://crates.io) once they are ready. Until then, nothing here is stable.

## Development

```console
$ cargo test --workspace --no-default-features
$ cargo test -p owlfold-laravel-php-session --features "database redis file laravel/database-sqlite"
```

Fixtures under `tests/fixtures` are made by PHP Laravel itself (see each crate's README), so the tests check against what PHP really writes.

## Why separate packages

Laravel Rust is a framework for Rust applications first. Running it next to an existing PHP Laravel application is one use case among many, so tools for that live here. If a feature makes sense for the framework itself, we propose it upstream as well.

## License

MIT. See [LICENSE.md](LICENSE.md).
