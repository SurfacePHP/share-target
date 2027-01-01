<p align="center">
  <a href="https://github.com/SurfacePHP/surface"><img src="docs/banner.svg" alt="SurfacePHP Share Target" width="100%"></a>
</p>

<p align="center"><strong>Receive Android shares and iOS Share Extension imports</strong></p>

<p align="center"><a href="LICENSE">MIT</a> · <a href="https://opencollective.com/surfacephp">Sponsor SurfacePHP</a></p>

Install from the local catalog with `surface plugin add share-target` and rebuild.
Use a custom build on Android 13+. Receive text, URLs shared as text and one or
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

**Extension upgrade on iOS and macOS:** use Swift 5.9 or newer to compile `native/ShareInbox.swift`
alongside the platform's `ShareViewController.swift`. Set *Objective-C
Bridging Header* on the extension target to `native/share-import.h` (or
include that header from the existing bridging header). Rebuild and embed
the extension. Run `bash tests/apple-import.sh` on a Mac with Xcode to
type-check both targets. The file transfer and publication tests also run
on Linux. The app's PHP API and existing queued entries are unchanged.

Imports copy at most 32 MiB, using small buffers, into a hidden staging
directory. The extension publishes a whole item only if fewer than eight
are queued. If the inbox is full or another extension holds the publication
lock, finish that import or clear an item and retry. Cancelling an import
or exceeding its two-minute deadline discards the staged files. The extension
checks monotonic time between copy operations and just before publication.
A delayed provider can only write to its original file descriptor, so it
cannot recreate files after cancellation. Rebuild the Swift and C files together.

On both Apple platforms the containing app reads the inbox on a serial worker.
`peek()` validates the manifest, attachment count, regular files and byte
lengths before returning a path. Missing, linked or malformed entries fail
with `invalid_share:<id>` or `invalid_file:<id>`; the item remains queued.
After user confirmation, pass just the 32 lowercase hex digits to `remove()`
to discard a damaged item. Retry `inbox_unavailable` after unlocking the device
and check `missing_app_group` against the app and extension entitlements.
If the worker times out after 30 seconds (`inbox_timeout`) or the host closes
(`host_closed`), check the queue again: deletion may already have started.
Repeating removal for an absent ID succeeds.

## Android and migration to 1.0.0

```sh
surface plugin add share-target
surface build . ../share.apk --platform android
```

Preserve the application's ID and process pending items before switching
storage locations. On a rejected import, show an error and leave previously
confirmed shares intact. Never infer a successful import from a launch
alone. The `incoming` example checks cancellation, restart and retry with a
separate sending app.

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

Linux and Windows: configure the file manager action to launch the packaged
application with `--surface-share` followed by 1–8 absolute paths to regular files.
Call `peek()` on launch. For example, run `surface build . ../receive` on Linux
and launch `../receive/surface --surface-share "$PWD/README.md"` with an existing
file. Confirm the dialog (Zenity on Linux, Windows PowerShell on Windows). Expect
one queued import containing a private copy, with `text` and `mime` set to `null`.
Only file actions are supported. Keep a stable app ID to find pending items across
launches. Finish processing before calling `remove()`.

In 1.0 RC, a cancelled dialog leaves the queue unchanged. A missing or failed
helper, a five-minute confirmation timeout, non-regular input, more than 32 MiB
combined or a full queue produces a `NativePluginException`. Handle errors in
the second callback of `then()`. After an error, call `peek()` again to inspect
the existing queue; use a fresh launch to retry an import. Repeating `remove()`
for an absent valid ID succeeds. An invalid ID raises `InvalidArgumentException`.
Desktop builds from source require Rust 1.89 or later for file locking.


## macOS desktop

Build `bash native/macos/build.sh /absolute/path/libsurface_plugin_share_target.dylib` for macOS 13+. Use macos/ShareViewController.swift as the principal class of a signed macOS Share Extension. Set SurfaceShareGroup in both Info.plists, enable the matching App Group in both profiles. Use text/URL and file activation rules. Open the app to consume the inbox.
