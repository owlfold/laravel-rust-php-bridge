# Changelog

## 0.1.0 — 2026-12-06

First release.

- `PhpSession::from_request` and `PhpSession::load` for Laravel Rust 0.2.
- PHP's `database`, `redis` and `file` session drivers (features of the same names).
- `session.encrypt`, `session.serialization` (`php` and `json`), custom cookie names, guards and guard classes.
- `PhpSessionConfig::from_env` with `PHP_SESSION_*` variables.
- The signed-in user (integer and string keys), the CSRF token, the previous URL.
- `AuthenticateSession`'s password check and the remember-me cookie's parts.
- A reader for PHP's `serialize()` format into `serde_json::Value`.
