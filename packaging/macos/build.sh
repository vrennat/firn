#!/bin/bash
# Build a local, ad-hoc signed copy. Leave installation to the owner of the Mac.
set -euo pipefail
cd "$(dirname "$0")/../.."

if [[ $(uname -s) != Darwin ]]; then
    echo "Build this bundle on a Mac." >&2
    exit 1
fi

target=${CARGO_TARGET_DIR:-target}
FIRN_COMMIT=$(git rev-parse --short HEAD)
export FIRN_COMMIT
cargo build --locked --release -p firn-app --bin firn-app --target-dir "$target"
binary="$target/release/firn-app"
arch=$(lipo -archs "$binary")
dest=dist
name=Firn.app
bundle="$dest/$name"
archive="Firn-Mac-$arch.zip"

mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources"
cp "$binary" "$bundle/Contents/MacOS/Firn"
cp packaging/macos/Firn.icns LICENSE NOTICE.md assets/audio/SOURCES.md "$bundle/Contents/Resources/"
cp packaging/macos/Info.plist "$bundle/Contents/"
# Which build it is: the day and the commit.
plutil -replace CFBundleVersion -string "$(date +%Y.%m.%d)" "$bundle/Contents/Info.plist"
plutil -replace FirnCommit -string "$FIRN_COMMIT" "$bundle/Contents/Info.plist"
plutil -lint "$bundle/Contents/Info.plist"
codesign --force --sign - --timestamp=none "$bundle"
codesign --verify --deep --strict "$bundle"

cd "$dest"
ditto -c -k --keepParent "$name" "$archive"
shasum -a 256 "$archive" > "$archive.sha256"
shasum -a 256 -c "$archive.sha256"
echo "$PWD/$archive"
