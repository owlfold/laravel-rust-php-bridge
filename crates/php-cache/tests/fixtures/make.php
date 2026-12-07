<?php

/**
 * Makes tests/fixtures/laravel.json: values as PHP Laravel's own cache stores write them (the
 * stores' protected serialize()), and what Cache::get() gives back for each, as JSON.
 *
 *   php tests/fixtures/make.php /path/to/laravel-app/vendor/autoload.php > tests/fixtures/laravel.json
 */

use Composer\InstalledVersions;
use Illuminate\Cache\DatabaseStore;
use Illuminate\Cache\RedisStore;
use Illuminate\Database\PostgresConnection;
use Illuminate\Database\MySqlConnection;

require $argv[1] ?? __DIR__.'/../../../../vendor/autoload.php';

class Point
{
    public int $x = 1;

    protected string $label = 'p';

    private array $tags = ['a'];
}

enum Status: string
{
    case Open = 'open';
}

$values = [
    'true' => true,
    'false' => false,
    'int' => 42,
    'negative_float' => -1.5,
    'numeric_string' => '12',
    'string' => 'Привет, "мир"; a:1:{}',
    'list' => [1, 'two', null],
    'map' => ['a' => 1, 'b' => ['c' => true]],
    'object' => new Point,
    'enum' => Status::Open,
];

$pdo = fn () => null;
$stores = [
    'redis' => (new ReflectionClass(RedisStore::class))->newInstanceWithoutConstructor(),
    'postgres' => new DatabaseStore(new PostgresConnection($pdo), 'cache'),
    'mysql' => new DatabaseStore(new MySqlConnection($pdo), 'cache'),
];

$cases = [];
foreach ($values as $name => $value) {
    $case = ['name' => $name];
    foreach ($stores as $store => $instance) {
        $serialize = new ReflectionMethod($instance, 'serialize');
        $unserialize = new ReflectionMethod($instance, 'unserialize');
        $stored = $serialize->invoke($instance, $value);
        $case[$store] = $stored;
        // What Cache::get() returns, in the JSON form the Rust reader gives (objects as data).
        $back = $unserialize->invoke($instance, $stored);
        $case['get'] = is_object($back) && ! $back instanceof UnitEnum ? null : $back;
    }
    $cases[] = $case;
}

echo json_encode([
    'laravel' => InstalledVersions::getPrettyVersion('laravel/framework'),
    'cases' => $cases,
], JSON_PRETTY_PRINT | JSON_UNESCAPED_UNICODE | JSON_UNESCAPED_SLASHES | JSON_INVALID_UTF8_SUBSTITUTE).PHP_EOL;
