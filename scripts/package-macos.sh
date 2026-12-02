#!/bin/bash

set -euo pipefail

if [[ "$(uname -s)" != Darwin || $# -gt 1 ]]; then
    printf 'On macOS, run %s [path-to-built-ferrum]\n' "$0" >&2
    exit 2
fi

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
if [[ $# -eq 1 ]]; then
    binary="$1"
    if [[ "$binary" != /* ]]; then
        binary="$PWD/$binary"
    fi
else
    cargo build --manifest-path "$root/Cargo.toml" --locked --release --target-dir "$root/target"
    binary="$root/target/release/ferrum"
fi

if [[ ! -f "$binary" || ! -x "$binary" ]]; then
    printf 'Ferrum executable not found: %s\n' "$binary" >&2
    exit 1
fi

cd "$root"
package_id="$(cargo pkgid --offline --locked)"
version="${package_id##*#}"
version="${version##*@}"
minimum_os="$(vtool -show-build "$binary" | awk '$1 == "minos" && !version { version = $2 } END { print version }')"
if [[ -z "$minimum_os" ]]; then
    printf 'Could not read the macOS deployment target from %s\n' "$binary" >&2
    exit 1
fi

mkdir -p "$root/target"
staging="$(mktemp -d "$root/target/.package-macos.XXXXXX")"
output="$root/target/Ferrum.app"
app="$staging/Ferrum.app"
previous="$staging/previous/Ferrum.app"

cleanup() {
    if [[ -e "$previous" || -L "$previous" ]]; then
        if [[ ! -e "$output" && ! -L "$output" ]]; then
            mv "$previous" "$root/target/" || return
        fi
    fi
    rm -rf "$staging"
}
trap cleanup EXIT

mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
install -m 755 "$binary" "$app/Contents/MacOS/ferrum"
install -m 644 "$root/packaging/macos/Info.plist" "$app/Contents/Info.plist"
install -m 644 "$root/packaging/macos/Ferrum.icns" "$app/Contents/Resources/Ferrum.icns"

plist="$app/Contents/Info.plist"
plutil -replace CFBundleShortVersionString -string "$version" "$plist"
plutil -replace LSMinimumSystemVersion -string "$minimum_os" "$plist"
plutil -lint "$plist"
codesign --force --sign - --timestamp=none "$app"
codesign --verify --strict "$app"

if [[ -e "$output" || -L "$output" ]]; then
    mkdir "$staging/previous"
    mv "$output" "$staging/previous/"
fi
mv "$app" "$root/target/"
printf 'Packaged %s\n' "$output"
