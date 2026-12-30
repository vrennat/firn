# Shared by the application and the native Windows test harness.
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
