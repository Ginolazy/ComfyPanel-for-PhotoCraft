#!/bin/bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
TURBO_SRC="$ROOT_DIR/src-turbo-bar"
TURBO_TARGET="$ROOT_DIR/src/turbo"

cleanup() {
    if [ -d "$TURBO_TARGET" ]; then
        echo "[build] Cleaning up temporary turbo assets..."
        rm -rf "$TURBO_TARGET"
    fi
}
trap cleanup EXIT

if [ ! -d "$TURBO_TARGET" ] && [ -d "$TURBO_SRC" ]; then
    echo "[build] Injecting temporary turbo assets..."
    cp -r "$TURBO_SRC" "$TURBO_TARGET"
fi

npm run tauri -- "$@"
python3 build_photocraft.py --skip-build

README_FILE="$ROOT_DIR/src-tauri/README_macOS.txt"
if [ -f "$README_FILE" ]; then
    for dmg_file in "$ROOT_DIR"/src-tauri/target/*/release/bundle/dmg/*.dmg "$ROOT_DIR"/src-tauri/target/release/bundle/dmg/*.dmg; do
        [ -f "$dmg_file" ] || continue
        echo "[build] Injecting README_macOS.txt into $dmg_file..."
        rw_dmg="${dmg_file%.dmg}_rw.dmg"
        mnt_dir="$(mktemp -d)"
        hdiutil convert "$dmg_file" -format UDRW -o "$rw_dmg" -quiet
        hdiutil attach "$rw_dmg" -mountpoint "$mnt_dir" -nobrowse -quiet
        cp "$README_FILE" "$mnt_dir/"
        chmod 644 "$mnt_dir/README_macOS.txt"
        hdiutil detach "$mnt_dir" -quiet
        rm -f "$dmg_file"
        hdiutil convert "$rw_dmg" -format UDZO -o "$dmg_file" -quiet
        rm -f "$rw_dmg"
        rmdir "$mnt_dir"
    done
fi
