#!/usr/bin/env bash
set -euo pipefail
root="$(cd -- "$(dirname -- "$0")/.." && pwd)"
temp="$(mktemp -d)"
trap 'rm -rf -- "$temp"' EXIT
cc -std=c11 -Wall -Wextra -Werror -O1 "$root/tests/apple-import.c" -o "$temp/import"
(cd "$temp" && ./import)
if [[ "$(uname -s)" != Darwin ]]; then
    echo 'BLOCKED: extension type checking requires macOS with Xcode'
    [[ "${1:-}" == --portable-only ]] && exit 0
    exit 1
fi
for platform in ios macos; do
    if [[ "$platform" == ios ]]; then
        sdk=iphonesimulator
        triple=ios16.0-simulator
    else
        sdk=macosx
        triple=macosx13.0
    fi
    xcrun --sdk "$sdk" swiftc -swift-version 5 -typecheck -application-extension \
        -target "$(uname -m)-apple-$triple" -sdk "$(xcrun --sdk "$sdk" --show-sdk-path)" \
        -module-cache-path "$temp/modules" -import-objc-header "$root/native/share-import.h" \
        "$root/native/ShareInbox.swift" "$root/$platform/ShareViewController.swift"
    echo "PASS: $platform extension type checking"
done
