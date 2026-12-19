<?php

declare(strict_types=1);

namespace Surface\ShareTarget;

use InvalidArgumentException;
use Surface\Native;
use Surface\NativeRequest;

final class ShareTarget
{
    /** Return the oldest share without deleting its private file copies. */
    public static function peek(): NativeRequest
    {
        return Native::request('share_target', 'peek');
    }

    public static function remove(string $id): NativeRequest
    {
        if (!preg_match('/\A[0-9a-f]{32}\z/', $id)) {
            throw new InvalidArgumentException('Invalid share ID.');
        }
        return Native::request('share_target', 'remove', ['id' => $id]);
    }
}
