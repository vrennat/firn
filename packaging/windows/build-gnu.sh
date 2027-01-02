#!/bin/bash
# Cross-build a native Windows x86-64 GUI program with MinGW-w64.
set -euo pipefail
cd "$(dirname "$0")/../.."
: "${MINGW_COPYING:?Set MINGW_COPYING to the MinGW-w64 COPYING file}"
[[ -s "$MINGW_COPYING" && ! -L dist ]]
export FIRN_COMMIT=${FIRN_COMMIT:-$(git rev-parse --short=8 HEAD)}
[[ "$FIRN_COMMIT" =~ ^[a-f0-9]{7,40}$ ]]
version=$(sed -n '/CFBundleShortVersionString/{n;s/[^0-9.]//g;p;}' packaging/macos/Info.plist)
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
build="$version ($(date +%Y.%m.%d), $FIRN_COMMIT)"
echo "$build"
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-target}
out=dist
if [[ ${1:-} == --compile-only ]]; then
    out=${2:?Supply an empty output directory}
    [[ "$out" = /* && ! -e "$out" && ! -L "$out" ]]
fi
mkdir -p "$out" "$CARGO_TARGET_DIR"
out=$(cd "$out" && pwd -P)
source packaging/windows/gnu-env.sh

# Use the same resource template as the Windows SDK build.
python3 -IB - "$version" "$build" "$out" <<'PY'
from pathlib import Path
import sys

template = Path("packaging/windows/Firn.rc.in").read_text(encoding="ascii")
text = template.replace("@ICON@", "packaging/windows/Firn.ico")
text = text.replace("@NUMBERS@", sys.argv[1].replace(".", ",") + ",0")
text = text.replace("@VERSION@", sys.argv[1]).replace("@BUILD@", sys.argv[2])
(Path(sys.argv[3]) / "Firn.rc").write_text(text, encoding="ascii")
PY
x86_64-w64-mingw32-windres -I . -i "$out/Firn.rc" -O coff -o "$out/Firn.res"
features=()
if [[ ${1:-} == --compile-only && ${FIRN_PREVIEW:-} == 1 &&
      ${FIRN_PRIVATE_TUNING:-} == 1 && -n ${FIRN_BATCH:-} ]]; then
    features=(--features=private-tuning)
fi
cargo rustc --locked --release -p firn-app --bin firn-app ${features[@]+"${features[@]}"} --target "$triple" -- \
    -C link-arg=-mwindows -C "link-arg=$out/Firn.res"
exe="$target/$triple/release/firn-app.exe"
x86_64-w64-mingw32-objcopy --only-keep-debug "$exe" "$out/Firn.debug"
x86_64-w64-mingw32-strip --strip-all "$exe" -o "$out/Firn.exe"
x86_64-w64-mingw32-objdump -p "$out/Firn.exe" > "$out/headers.txt"
grep -E '(^Subsystem|StackReserve|DLL Name:)' "$out/headers.txt"
if [[ ${1:-} == --compile-only ]]; then
    printf '%s\n' "$build" > "$out/build.txt"
    exit 0
fi
python3 -IB packaging/notices.py "$triple" dist/THIRD-PARTY-LICENSES.txt --mingw-copying "$MINGW_COPYING"
python3 -IB packaging/windows/package.py "$build"
