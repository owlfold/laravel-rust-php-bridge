<?php

/**
 * Makes tests/fixtures/writing.json: how PHP Laravel writes session data and session cookies, for
 * the tests of what this crate writes. Laravel's and Symfony's own classes, no key involved.
 *
 *   php tests/fixtures/make-writing.php /path/to/laravel-app/vendor/autoload.php > tests/fixtures/writing.json
 */

use Composer\InstalledVersions;
use Symfony\Component\HttpFoundation\Cookie;

require $argv[1] ?? __DIR__.'/../../../../vendor/autoload.php';

// Session data with what json_encode() and serialize() treat specially.
$attributes = [
    '_token' => 'Hx0rTqA9KbZcWv3LmN8pQs2Ud5Ye7Rf1Gi4Jk6Ol',
    '_previous' => ['url' => 'https://example.com/ru/quizzes/php-basics?utm_source=x&a=1', 'route' => 'quizzes.show'],
    '_flash' => ['old' => [], 'new' => []],
    'pending_quiz' => ['slug' => 'php-basics', 'answers' => [12 => 1, 13 => 0]],
    'list' => ['a', 'b'],
    'name' => 'Мария "q" \\ / <b> \'x\' 😀',
    'control' => "tab\tnew\nline\x01",
    'numbers' => [0, -7, 19.5, 1.0, 0.1],
    'flags' => [true, false, null],
    'empty' => [],
];

// Cookies as StartSession and the CSRF middleware make them, after EncryptCookies (the value here
// stands for the encrypted one: base64 with '+', '/' and '='), written by Cookie::__toString().
// Max-Age counts from time(): wait for the start of a second so all of them share one.
$now = time();
while (time() === $now) {
    usleep(1000);
}
$now = time();
$expires = $now + 7200;
$value = 'eyJpdiI6Ij+/abc=';
$session = new Cookie('laravel_session', $value, $expires, '/', null, null, true, false, 'lax', false);
$xsrf = new Cookie('XSRF-TOKEN', $value, $expires, '/', null, null, false, false, 'lax', false);
$https = clone $session;
$https->setSecureDefault(true); // Response::prepare() for an HTTPS request
$everything = new Cookie('laravel_session', $value, 0, '/app', '.example.com', true, true, false, 'strict', true);
$noSameSite = new Cookie('XSRF-TOKEN', $value, $expires, '/', null, false, false, false, null, false);

$cookies = [
    'session' => (string) $session,
    'xsrf' => (string) $xsrf,
    'session_https' => (string) $https,
    'everything' => (string) $everything,
    'no_same_site' => (string) $noSameSite,
];
if (time() !== $now) {
    fwrite(STDERR, "a second passed while writing the cookies; run again\n");
    exit(1);
}

echo json_encode([
    'note' => 'Made by make-writing.php with Laravel\'s and Symfony\'s classes; no key involved.',
    'laravel' => InstalledVersions::getPrettyVersion('laravel/framework'),
    'attributes' => $attributes,
    // Store::save(): json_encode($attributes, JSON_INVALID_UTF8_SUBSTITUTE) or serialize()
    'data_json' => json_encode($attributes, JSON_INVALID_UTF8_SUBSTITUTE),
    'data_php' => serialize($attributes),
    // DatabaseSessionHandler and the Redis cache store
    'database_json' => base64_encode(json_encode($attributes, JSON_INVALID_UTF8_SUBSTITUTE)),
    'redis_json' => serialize(json_encode($attributes, JSON_INVALID_UTF8_SUBSTITUTE)),
    'now' => $now,
    'expires' => $expires,
    'cookie_value' => $value,
    'cookies' => $cookies,
], JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE), "\n";
