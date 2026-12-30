#!/bin/bash
# Platform adapters for preview.py. Device routing and credentials stay local.
set -euo pipefail
umask 077
step=${1:?Supply the requested build phase}
: "${FIRN_BATCH:?}" "${FIRN_EXACT:?}" "${FIRN_COMMIT:?}" "${CARGO_TARGET_DIR:?}"
[[ $FIRN_PREVIEW == 1 && $FIRN_COMMIT == "${FIRN_EXACT:0:8}" ]]
[[ $FIRN_EXACT == "$(git rev-parse HEAD)" && $FIRN_BATCH == */"$FIRN_EXACT" ]]
[[ $CARGO_TARGET_DIR == "$(cd target && pwd -P)" && -d "$FIRN_BATCH" ]]
export CARGO_INCREMENTAL=0 CARGO_NET_OFFLINE=true
root=$CARGO_TARGET_DIR
work="$root/private/$FIRN_EXACT"
mkdir -p "$work"
[[ $(cd "$work" && pwd -P) == "$work" ]]
artifact() {
    local file
    for file do
        [[ -s $file && -f $file && ! -L $file ]]
        echo "ARTIFACT $file"
    done
}
input() { python3 -B packaging/private/preview.py artifact "$@"; }
stage() {
    # Disposable packaging inputs. Never compile here or touch dist in a slot.
    dest=$(mktemp -d "$work/$step.XXXXXXXX")
    git archive "$FIRN_EXACT" | tar -xf - -C "$dest"
    cd "$dest"
    mkdir dist
}
case $step in
    windows|cross|pack-win) export CARGO_TARGET_DIR="$root/winbuild" ;;
    *) export CARGO_TARGET_DIR="$root/macbuild" ;;
esac
case $step in
    cross)
        mkdir -p "$CARGO_TARGET_DIR"
        out=$(mktemp -d "$work/cross.XXXXXXXX")
        source packaging/windows/gnu-env.sh
        cargo test --locked --offline --release -p firn-app --features rhythm --lib \
            --target "$triple" --no-run --message-format=json-render-diagnostics > "$out/build.jsonl"
        exe=$(python3 -IB - "$out/build.jsonl" <<'PY'
import json, sys
with open(sys.argv[1]) as stream:
    exe, = (a['executable'] for a in map(json.loads, stream)
            if a.get('executable') and a['profile']['test'] and a['target']['name']=='firn_app')
print(exe)
PY
)
        case "$exe" in
            "$target/$triple/release/deps"/firn_app-*.exe|\
            "$target/$triple/release/build/firn-app/"*/out/firn_app-*.exe) ;;
            *) echo "Unexpected test artifact" >&2; exit 1 ;;
        esac
        [[ -f "$exe" && ! -L "$exe" ]]
        x86_64-w64-mingw32-strip --strip-all "$exe" -o "$out/Checks.exe"
        artifact "$out/Checks.exe"
        ;;
    windows)
        out=$(mktemp -d "$work/win.XXXXXXXX")
        bash packaging/windows/build-gnu.sh --compile-only "$out/files"
        artifact "$out/files"/{Firn.exe,Firn.debug,build.txt}
        ;;
    mac)
        bash packaging/macos/build.sh --compile-only
        raw="$CARGO_TARGET_DIR/release/firn-app"
        out=$(mktemp -d "$work/mac.XXXXXXXX")
        [[ -d "$raw.dSYM" && ! -L "$raw.dSYM" ]]
        ditto --norsrc --noextattr "$raw.dSYM" "$out/Firn.dSYM"
        dwarfdump --uuid "$raw" > "$out/uuids"
        [[ -s "$out/uuids" ]]
        dwarfdump --uuid "$out/Firn.dSYM" | cut -d' ' -f2 > "$out/symbols"
        cut -d' ' -f2 "$out/uuids" | cmp - "$out/symbols"
        ditto -c -k --norsrc --noextattr --keepParent "$out/Firn.dSYM" "$out/Firn.dSYM.zip"
        cp "$raw" "$out/Firn"
        # Apple silicon requires an ad hoc signature even for local execution.
        strip -S "$out/Firn"
        codesign --verify --strict "$out/Firn"
        artifact "$out"/{Firn,Firn.dSYM.zip}
        ;;
    mac-local)
        binary=$(input mac Firn)
        bash packaging/private/shell.sh "$binary" "$work" "$FIRN_COMMIT"
        ;;
    pack-mac)
        binary=$(input mac Firn)
        stage
        bash packaging/macos/package.sh "$binary"
        product="$dest/dist/Firn-Mac-$(lipo -archs "$binary").zip"
        artifact "$product" "$product.sha256"
        ;;
    pack-win)
        binary=$(input windows Firn.exe)
        version=$(input windows build.txt)
        stage
        cp "$binary" dist/
        python3 -IB packaging/notices.py x86_64-pc-windows-gnu dist/THIRD-PARTY-LICENSES.txt \
            --mingw-copying "${MINGW_COPYING:?}"
        python3 -IB packaging/windows/package.py "$(cat "$version")"
        product="$dest/dist/Firn-Windows-x86_64.zip"
        unzip -p "$product" Firn/Firn.exe | cmp - "$binary"
        artifact "$product" "$product.sha256"
        ;;
    sign)
        binary=$(input mac Firn)
        product="Firn-Mac-$(lipo -archs "$binary").zip"
        package=$(input pack-mac "$product")
        stage
        ditto -x -k "$package" dist
        bash packaging/macos/notarize.sh
        archive="$dest/dist/public/$product"
        mkdir verify
        ditto -x -k "$archive" verify
        binary="$dest/verify/Firn.app/Contents/MacOS/Firn"
        codesign --verify --deep --strict "$dest/verify/Firn.app"
        bash packaging/private/shell.sh "$binary" "$work" "$FIRN_COMMIT"
        artifact "$archive" "$archive.sha256" "$binary"
        ;;
    *) echo "Unknown build phase: $step" >&2; exit 2 ;;
esac
echo "PASS $step $FIRN_EXACT"
