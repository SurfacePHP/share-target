<p align="center">
  <a href="https://github.com/SurfacePHP/surface"><img src="docs/banner.svg" alt="SurfacePHP Share Target" width="100%"></a>
</p>

<p align="center"><strong>Receive Android shares and iOS Share Extension imports</strong></p>

<p align="center">
  <a href="https://packagist.org/packages/surfacephp/share-target"><img alt="Packagist downloads" src="https://img.shields.io/packagist/dt/surfacephp/share-target?style=flat-square&amp;logo=packagist"></a>
</p>

<p align="center"><a href="LICENSE">MIT</a> · <a href="https://opencollective.com/surfacephp">Sponsor SurfacePHP</a></p>

Android 13+ custom builds. Receive text, URLs shared as text and one or
multiple attachments through the Android Sharesheet. This package adds an
exported receiver activity. It is unavailable in Surface Go.

## iOS

Set `SURFACE_SHARE_TARGET_GROUP=group.your.bundle.id` before building. Add an
iOS 16+ Share Extension target with `ios/ShareViewController.swift`, and set
`SurfaceShareGroup` in its Info.plist to the same value. Enable that App Group
in both targets and profiles. Set `NSExtensionPrincipalClass` to
`$(PRODUCT_MODULE_NAME).ShareViewController` instead of using a storyboard.
Use the `com.apple.share-services` extension point with activation for text,
one web URL and up to eight files. Embed the signed extension in `PlugIns`
and sign the containing app. Open the app manually to consume the shared inbox.

```sh
composer require surfacephp/share-target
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


## Desktop support

Linux and Windows: configure the file manager action to launch the packaged application with `--surface-share` followed by 1–8 absolute file paths. Call peek on launch. Requires confirmation (Zenity or Windows PowerShell). Private copies are limited to 32 MiB per import. This is a file action, not a system-wide share sheet. No text import on these targets.


## macOS desktop

Build `bash native/macos/build.sh /absolute/path/libsurface_plugin_share_target.dylib` for macOS 13+. Use macos/ShareViewController.swift as the principal class of a signed macOS Share Extension. Set SurfaceShareGroup in both Info.plists, enable the matching App Group in both profiles. Use text/URL and file activation rules. Open the app to consume the inbox.
