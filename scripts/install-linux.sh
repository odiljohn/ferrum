#!/bin/bash
# Build Ferrum and install it for the current user: the binary in
# ~/.local/bin and a desktop entry so it appears in the application launcher.

set -euo pipefail

if [[ "$(uname -s)" != Linux || $# -gt 1 ]]; then
    printf 'On Linux, run %s [path-to-built-ferrum]\n' "$0" >&2
    exit 2
fi

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
if [[ $# -eq 1 ]]; then
    binary="$1"
else
    cargo build --manifest-path "$root/Cargo.toml" --locked --release --target-dir "$root/target"
    binary="$root/target/release/ferrum"
fi

if [[ ! -f "$binary" || ! -x "$binary" ]]; then
    printf 'Ferrum executable not found: %s\n' "$binary" >&2
    exit 1
fi

prefix="${PREFIX:-$HOME/.local}"
data="$prefix/share"

install -Dm 755 "$binary" "$prefix/bin/ferrum"
install -Dm 644 "$root/assets/brand/ferrum-mark.png" "$data/icons/hicolor/96x96/apps/app.ferrum.png"
install -Dm 644 "$root/packaging/linux/app.ferrum.desktop" "$data/applications/app.ferrum.desktop"
sed -i "s|^Exec=.*|Exec=$prefix/bin/ferrum|" "$data/applications/app.ferrum.desktop"

command -v update-desktop-database >/dev/null && update-desktop-database -q "$data/applications" || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -qtf "$data/icons/hicolor" || true

printf 'Installed %s\n' "$prefix/bin/ferrum"
