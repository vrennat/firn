#!/bin/bash
# Build a local, ad-hoc signed copy. Leave installation to the owner of the Mac.
set -euo pipefail
cd "$(dirname "$0")/../.."

if [[ $(uname -s) != Darwin ]]; then
    echo "Build this bundle on a Mac." >&2
    exit 1
fi

target=${CARGO_TARGET_DIR:-target}
FIRN_COMMIT=${FIRN_COMMIT:-$(git rev-parse --short=8 HEAD)}
export FIRN_COMMIT
# Mask source paths in diagnostics. Strip the linker's separate object
# paths from the shipping copy only, before applying the final signature.
mkdir -p "$target"
build_dir=$(cd "$target" && pwd -P)
cargo_home=${CARGO_HOME:-$HOME/.cargo}
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$PWD=firn"$'\x1f'"--remap-path-prefix=$cargo_home=cargo"$'\x1f'"--remap-path-prefix=$build_dir=build"
features=""
if [[ ${FIRN_PREVIEW:-} == 1 ]]; then features=rhythm; fi
cargo build --locked --release -p firn-app --bin firn-app --features="$features" --target-dir "$target"
binary="$target/release/firn-app"
arch=$(lipo -archs "$binary")
dest=dist
name=Firn.app
bundle="$dest/$name"
archive="Firn-Mac-$arch.zip"

[[ ! -L "$dest" && ! -L "$bundle" ]]
rm -rf "$bundle"
rm -f "$dest/$archive" "$dest/$archive.sha256"
mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources"
exe="$bundle/Contents/MacOS/Firn"
cp "$binary" "$exe"
strip -S "$exe"
for folder in "$HOME" "$PWD" "$build_dir" "$cargo_home" "${cargo_home%/.cargo}"; do
    case "$folder" in ""|"/") continue ;; esac
    if LC_ALL=C grep -aFq -- "$folder/" "$exe"; then
        echo "A local path remains in the executable." >&2
        exit 1
    else
        [[ $? == 1 ]] || exit 1
    fi
done
cp packaging/macos/Firn.icns LICENSE NOTICE.md assets/audio/SOURCES.md "$bundle/Contents/Resources/"
triple=$(rustc -vV | awk '/^host:/ {print $2}')
[[ "$triple" == *-apple-darwin ]]
python3 -IB packaging/notices.py "$triple" "$bundle/Contents/Resources/THIRD-PARTY-LICENSES.txt"
cp packaging/macos/Info.plist "$bundle/Contents/"
# Which build it is: the day and the commit.
plutil -replace CFBundleVersion -string "$(date +%Y.%m.%d)" "$bundle/Contents/Info.plist"
plutil -replace FirnCommit -string "$FIRN_COMMIT" "$bundle/Contents/Info.plist"
plutil -lint "$bundle/Contents/Info.plist"
codesign --force --sign - --timestamp=none "$bundle"
codesign --verify --deep --strict "$bundle"

cd "$dest"
ditto -c -k --norsrc --noextattr --keepParent "$name" "$archive"
shasum -a 256 "$archive" > "$archive.sha256"
shasum -a 256 -c "$archive.sha256"
echo "$PWD/$archive"
