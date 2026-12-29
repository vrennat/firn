#!/bin/bash
# Apply the public signature to a copy. A developer build in dist stays local.
set -euo pipefail
cd "$(dirname "$0")/../.."

: "${FIRN_SIGNING_IDENTITY:?Set the Developer ID Application signing identity}"
: "${FIRN_NOTARY_PROFILE:?Set the notarytool keychain profile name}"
[[ $(uname -s) == Darwin && ! -L dist && ! -L dist/public ]]
commit=${FIRN_COMMIT:-$(git rev-parse --short=8 HEAD)}
source=dist/Firn.app
[[ -d "$source" && ! -L "$source" ]]
codesign --verify --strict --deep "$source"
[[ -z "$(find "$source" -type l -print)" ]]
plist="$source/Contents/Info.plist"
[[ $(plutil -extract FirnCommit raw "$plist") == "$commit" ]]
[[ $(plutil -extract CFBundleIdentifier raw "$plist") == io.github.vrennat.firn ]]
[[ $(plutil -extract CFBundleShortVersionString raw "$plist") == \
   "$(plutil -extract CFBundleShortVersionString raw packaging/macos/Info.plist)" ]]
arch=$(lipo -archs "$source/Contents/MacOS/Firn")
case "$arch" in arm64|x86_64) ;; *) echo "Expected a single native architecture" >&2; exit 1 ;; esac
name="Firn-Mac-$arch.zip"
dest="$PWD/dist/public"
mkdir -p "$dest"
for item in Firn.app "$name" "$name.sha256"; do
    if [[ -e "$dest/$item" || -L "$dest/$item" ]]; then
        echo "Move the previous public build out of dist/public first." >&2
        exit 1
    fi
done
stage=$(mktemp -d "$dest/.notary.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
app="$stage/Firn.app"
ditto --norsrc --noextattr "$source" "$app"
resources="$app/Contents/Resources"
for file in LICENSE NOTICE.md assets/audio/SOURCES.md; do
    cmp "$file" "$resources/${file##*/}"
done
triple=$(rustc -vV | awk '/^host:/ {print $2}')
python3 -IB packaging/notices.py "$triple" "$stage/notices.txt"
cmp "$stage/notices.txt" "$resources/THIRD-PARTY-LICENSES.txt"
codesign --force --sign "$FIRN_SIGNING_IDENTITY" --options runtime --timestamp "$app"
codesign --verify --strict --deep "$app"
codesign -d --verbose=4 "$app" 2>"$stage/signature"
grep -q '^Authority=Developer ID Application:' "$stage/signature"
grep -q '^Timestamp=' "$stage/signature"
grep -q 'flags=.*runtime' "$stage/signature"

cd "$stage"
ditto -c -k --norsrc --noextattr --keepParent Firn.app submission.zip
xcrun notarytool submit submission.zip --keychain-profile "$FIRN_NOTARY_PROFILE" \
    --wait --timeout 25m --output-format json > response.json
status=$(plutil -extract status raw response.json)
echo "Notarization $(plutil -extract id raw response.json) $status"
[[ "$status" == Accepted ]]
xcrun stapler staple "$app"
xcrun stapler validate "$app"

# Only the stapled app belongs in the download.
ditto -c -k --norsrc --noextattr --keepParent Firn.app "$name"
shasum -a 256 "$name" >"$name.sha256"
unzip -tq "$name"
unzip -q "$name" -d open
[[ ! -e open/__MACOSX ]]
codesign --verify --strict --deep open/Firn.app
xcrun stapler validate open/Firn.app
spctl -a --type execute open/Firn.app
cmp Firn.app/Contents/MacOS/Firn open/Firn.app/Contents/MacOS/Firn
cmp notices.txt open/Firn.app/Contents/Resources/THIRD-PARTY-LICENSES.txt
mv Firn.app "$name.sha256" "$name" "$dest/"
cd "$dest"
shasum -a 256 -c "$name.sha256"
echo "$dest/$name"
