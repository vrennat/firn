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
features=()
if [[ ${1:-} == --compile-only && ${FIRN_PREVIEW:-} == 1 &&
      ${FIRN_PRIVATE_TUNING:-} == 1 && -n ${FIRN_BATCH:-} ]]; then
    features=(--features=private-tuning)
fi
# Generate symbols while rustc's temporary native archives still exist.
# Scope this to the application so dependencies keep their warm cache.
builder=(cargo)
if [[ ${1:-} == --compile-only ]]; then
    builder+=(--config 'profile.release.package.firn-app.split-debuginfo="packed"')
fi
"${builder[@]}" build --locked --release -p firn-app --bin firn-app ${features[@]+"${features[@]}"} --target-dir "$target"
if [[ ${1:-} == --compile-only ]]; then exit 0; fi
exec /bin/bash packaging/macos/package.sh "$build_dir/release/firn-app"
