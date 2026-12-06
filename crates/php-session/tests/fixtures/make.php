<?php

/**
 * Makes tests/fixtures/laravel.json: what a PHP Laravel application puts into the browser and its
 * session stores, produced by Laravel's own classes with throwaway keys (never a real APP_KEY).
 *
 * Run it with any Laravel application's autoloader:
 *
 *   php tests/fixtures/make.php /path/to/laravel-app/vendor/autoload.php > tests/fixtures/laravel.json
 */

use Composer\InstalledVersions;
use Illuminate\Auth\SessionGuard;
use Illuminate\Cookie\CookieValuePrefix;
use Illuminate\Encryption\Encrypter;
use Illuminate\Support\MessageBag;
use Illuminate\Support\ViewErrorBag;

require $argv[1] ?? __DIR__.'/../../../../vendor/autoload.php';

function key_for(string $cipher): string
{
    return 'base64:'.base64_encode(Encrypter::generateKey($cipher));
}

function raw(string $key): string
{
    return base64_decode(substr($key, 7));
}

$cbcKey = key_for('AES-256-CBC');
$gcmKey = key_for('AES-256-GCM');
$cbc = new Encrypter(raw($cbcKey), 'AES-256-CBC');
$gcm = new Encrypter(raw($gcmKey), 'AES-256-GCM');

$cookieName = 'laravel_session';
$sessionId = bin2hex(random_bytes(20));
$guardHash = sha1(SessionGuard::class);
$passwordHash = '$2y$12$fixturefixturefixturefuWg2l1hVZ9qJ0m8n0bXq0bS8b7lR5n2';
// SessionGuard::hashPasswordForCookie() with the application key as the hash key (AuthManager).
$passwordMac = hash_hmac('sha256', $passwordHash, $cbcKey);

$attributes = [
    '_token' => 'csrf-fixture-token',
    '_previous' => ['url' => 'https://example.com/account', 'route' => 'account'],
    '_flash' => ['old' => [], 'new' => []],
    "login_web_{$guardHash}" => 42,
    'password_hash_web' => $passwordMac,
    'cart' => ['items' => [3, 5, 8], 'total' => 19.5, 'coupon' => null],
    'name' => 'Мария',
    'admin' => false,
];

// PHP serialization keeps objects; the validation errors bag is the usual one.
$withErrors = $attributes + [
    'errors' => (new ViewErrorBag)->put('default', new MessageBag(['email' => ['The email field is required.']])),
];

$php = serialize($withErrors);
$json = json_encode($attributes, JSON_INVALID_UTF8_SUBSTITUTE);

$cookie = fn (Encrypter $e, string $key, string $name, string $value) => $e->encrypt(CookieValuePrefix::create($name, raw($key)).$value, false);

echo json_encode([
    'note' => 'Throwaway keys made by make.php for tests; not a secret of any environment.',
    'laravel' => InstalledVersions::getPrettyVersion('laravel/framework'),
    'cbc_key' => $cbcKey,
    'gcm_key' => $gcmKey,
    'cookie_name' => $cookieName,
    'session_id' => $sessionId,
    'guard_hash' => $guardHash,
    'password_hash' => $passwordHash,
    'attributes' => $attributes,
    // EncryptCookies: encrypt(CookieValuePrefix . value, serialize: false)
    'cookie_cbc' => $cookie($cbc, $cbcKey, $cookieName, $sessionId),
    'cookie_gcm' => $cookie($gcm, $gcmKey, $cookieName, $sessionId),
    'remember_name' => "remember_web_{$guardHash}",
    'remember_cookie' => $cookie($cbc, $cbcKey, "remember_web_{$guardHash}", "42|remember-token|{$passwordMac}"),
    // Store::save() with 'serialization' => 'php' (the default) and 'json'
    'data_php' => $php,
    'data_json' => $json,
    // DatabaseSessionHandler: base64_encode($data)
    'database_php' => base64_encode($php),
    'database_json' => base64_encode($json),
    // CacheBasedSessionHandler on RedisStore: serialize($data)
    'redis_php' => serialize($php),
    // EncryptedStore ('encrypt' => true): encrypt($data), which serializes the string first
    'encrypted_json' => $cbc->encrypt($json),
    'encrypted_php' => $cbc->encrypt($php),
], JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE), "\n";
