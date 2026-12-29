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
mkdir -p dist "$CARGO_TARGET_DIR"
target=$(cd "$CARGO_TARGET_DIR" && pwd -P)
triple=x86_64-pc-windows-gnu
export CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc
export CXX_x86_64_pc_windows_gnu=x86_64-w64-mingw32-g++
export AR_x86_64_pc_windows_gnu=x86_64-w64-mingw32-ar
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER="$CC_x86_64_pc_windows_gnu"
flags=(-C target-feature=+crt-static -C link-arg=-Wl,--stack,8388608
       -C link-arg=-static-libgcc -C link-arg=-static
       "--remap-path-prefix=$PWD=firn" "--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=cargo"
       "--remap-path-prefix=$target=build")
if [[ -n "${FIRN_WINDOWS_SYSROOT:-}" ]]; then
    [[ -d "$FIRN_WINDOWS_SYSROOT/lib/rustlib/$triple/lib" ]]
    flags+=("--sysroot=$FIRN_WINDOWS_SYSROOT" "--remap-path-prefix=$FIRN_WINDOWS_SYSROOT=rust")
fi
printf -v encoded '%s\x1f' "${flags[@]}"
export CARGO_ENCODED_RUSTFLAGS=${encoded%$'\x1f'}

# Use the same resource template as the Windows SDK build.
python3 -IB - "$version" "$build" <<'PY'
from pathlib import Path
import sys

template = Path("packaging/windows/Firn.rc.in").read_text(encoding="ascii")
text = template.replace("@ICON@", "packaging/windows/Firn.ico")
text = text.replace("@NUMBERS@", sys.argv[1].replace(".", ",") + ",0")
text = text.replace("@VERSION@", sys.argv[1]).replace("@BUILD@", sys.argv[2])
Path("dist/Firn.rc").write_text(text, encoding="ascii")
PY
x86_64-w64-mingw32-windres -I . -i dist/Firn.rc -O coff -o dist/Firn.res
features=""
if [[ ${FIRN_PREVIEW:-} == 1 ]]; then features=rhythm; fi
cargo rustc --locked --release -p firn-app --bin firn-app --features="$features" --target "$triple" -- \
    -C link-arg=-mwindows -C "link-arg=$PWD/dist/Firn.res"
exe="$target/$triple/release/firn-app.exe"
x86_64-w64-mingw32-objcopy --only-keep-debug "$exe" dist/Firn.debug
x86_64-w64-mingw32-strip --strip-all "$exe" -o dist/Firn.exe
x86_64-w64-mingw32-objdump -p dist/Firn.exe > dist/headers.txt
grep -E '(^Subsystem|StackReserve|DLL Name:)' dist/headers.txt
python3 -IB packaging/notices.py "$triple" dist/THIRD-PARTY-LICENSES.txt --mingw-copying "$MINGW_COPYING"
python3 -IB packaging/windows/package.py "$build"
