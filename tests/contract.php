<?php
declare(strict_types=1);

use Surface\ShareTarget\ShareTarget;

require ($argv[1] ?? dirname(__DIR__) . '/vendor/autoload.php');
require_once dirname(__DIR__) . '/src/ShareTarget.php';

function surface_native_call(string $plugin, string $op, string $payload): string
{
    global $calls;
    $calls[] = [$plugin, $op, json_decode($payload, true)];
    return '{"ok":true,"value":null}';
}

$calls = [];
foreach (['', '../files', str_repeat('a', 33)] as $id) {
    try {
        ShareTarget::remove($id);
        throw new LogicException('Invalid share ID accepted');
    } catch (InvalidArgumentException) {
    }
}
$id = str_repeat('a', 32);
ShareTarget::peek();
ShareTarget::remove($id);
if ($calls !== [['share_target', 'peek', []], ['share_target', 'remove', ['id' => $id]]]) {
    throw new LogicException('Unexpected share request');
}
echo "Share Target PHP contract passed\n";
