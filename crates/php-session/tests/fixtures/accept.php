<?php

/**
 * Has PHP Laravel read back a session this crate started (examples/guest_session.rs): the
 * cookies through Symfony's parser and EncryptCookies' decryption, the stored data through
 * Laravel's session Store. Prints "accepted" or fails with the first difference.
 *
 *   cargo run --example guest_session | php tests/fixtures/accept.php /path/to/laravel-app/vendor/autoload.php
 */

use Illuminate\Cookie\CookieValuePrefix;
use Illuminate\Encryption\Encrypter;
use Illuminate\Session\ArraySessionHandler;
use Illuminate\Session\Store;
use Symfony\Component\HttpFoundation\Cookie;

require $argv[1] ?? __DIR__.'/../../../../vendor/autoload.php';

function check(bool $ok, string $what): void
{
    if (! $ok) {
        fwrite(STDERR, "not accepted: {$what}\n");
        exit(1);
    }
}

$rust = json_decode(stream_get_contents(STDIN), true, flags: JSON_THROW_ON_ERROR);
$key = base64_decode(substr($rust['key'], 7));
$encrypter = new Encrypter($key, 'AES-256-CBC');

// The browser sends the value back as it got it; PHP's $_COOKIE URL-decodes it. Then
// EncryptCookies::decrypt(): decrypt without unserializing, then the cookie name's prefix.
$read = function (string $header) use ($encrypter, $key): array {
    $cookie = Cookie::fromString($header, decode: true);
    $plain = $encrypter->decrypt($cookie->getValue(), false);

    return [$cookie, CookieValuePrefix::validate($cookie->getName(), $plain, [$key])];
};

[$xsrf, $token] = $read($rust['set_cookie'][0]);
[$session, $id] = $read($rust['set_cookie'][1]);
check($xsrf->getName() === 'XSRF-TOKEN', 'the first cookie is XSRF-TOKEN');
check($token === $rust['token'], 'XSRF-TOKEN holds the CSRF token');
check($session->getName() === $rust['cookie_name'], 'the session cookie name');
check($id === $rust['id'], 'the session cookie holds the session id');
check(! $xsrf->isHttpOnly() && $session->isHttpOnly(), 'httponly only on the session cookie');
check($xsrf->isSecure() && $session->isSecure(), 'secure (an HTTPS request)');
check($session->getSameSite() === 'lax' && $session->getPath() === '/', 'samesite and path');
// Max-Age counts from PHP's clock here, so compare the expires date Rust wrote.
check(str_contains($rust['set_cookie'][1], '; expires='.gmdate('D, d M Y H:i:s T', $rust['now'] + $rust['lifetime']).'; Max-Age='.$rust['lifetime'].';'), 'the session lifetime');

// The same cookie made by Symfony is the same header, byte for byte.
$symfony = new Cookie($rust['cookie_name'], $session->getValue(), $rust['now'] + $rust['lifetime'], '/', null, true, true, false, 'lax');
check(preg_replace('/Max-Age=\d+/', '', (string) $symfony) === preg_replace('/Max-Age=\d+/', '', $rust['set_cookie'][1]), 'the Set-Cookie header as Symfony writes it');

// Store::start() over the stored data: the same token, nothing regenerated.
$handler = new ArraySessionHandler(120);
$handler->write($id, $rust['data']);
$store = new Store($rust['cookie_name'], $handler, $id, 'json');
$store->start();
check($store->getId() === $rust['id'], 'Store keeps the session id');
check($store->token() === $rust['token'], 'Store reads the same _token');
check($store->previousUrl() === 'https://example.com/en/quizzes', 'Store reads _previous.url');
check(json_encode($store->all(), JSON_INVALID_UTF8_SUBSTITUTE) === $rust['data'], 'PHP writes the same data back');

echo "accepted\n";
