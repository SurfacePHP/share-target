# SurfacePHP Share Target

Android 13+ custom builds. Receive text, URLs shared as text and one or
multiple attachments through the Android Sharesheet. This package adds an
exported receiver activity. It is unavailable in Surface Go and on iOS.

```sh
composer config repositories.share-target vcs https://github.com/SurfacePHP/share-target.git
composer require surfacephp/share-target:dev-main
surface build . ../share.apk --platform android
```

After user confirmation, the receiver copies granted `content://` attachments
to private no-backup storage and opens the app. Call `peek()` on launch,
resume, or when the user opens your inbox:

```php
use Surface\ShareTarget\ShareTarget;

ShareTarget::peek()->then(function (?array $share) use ($import) {
    if ($share === null) return;
    $import($share['text'], $share['files']);
    ShareTarget::remove($share['id'])->then(function (bool $removed) {
        if (!$removed) throw new RuntimeException('Failed to remove share');
    });
});
```

`remove()` deletes all files in the share. Complete your import before
removing it. Each attachment has `path`, `bytes`, and optional `mime`.
Treat text, declared MIME types and content as untrusted. Do not execute
attachments or automatically follow links.

Limits: eight queued shares, eight files and 32 MiB total per share, text
up to 65,536 UTF-16 code units. The receiver rejects file URLs and providers
owned by this app. A cancelled import does not enqueue a share.

`receiver.aar` contains only the Android manifest. Rebuild with
`zip -Xq receiver.aar AndroidManifest.xml`. The AndroidX dependency selects
the Gradle manifest merger. Run `php tests/contract.php /path/to/surface/autoload.php`
for the PHP contract. Verify real shares on Android before publishing.
