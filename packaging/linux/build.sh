#!/bin/bash
# Builds a folder for Linux desktops and packs it: the program, and what a menu needs to show it.
set -euo pipefail
cd "$(dirname "$0")/../.."

if [[ $(uname -s) != Linux ]]; then
    echo "Build this package on Linux." >&2
    exit 1
fi

target=${CARGO_TARGET_DIR:-target}
# A copy without Git has to be told its commit.
FIRN_COMMIT=${FIRN_COMMIT:-$(git rev-parse --short=8 HEAD)}
export FIRN_COMMIT
version=$(sed -n '/CFBundleShortVersionString/{n;s/[^0-9.]//g;p;}' packaging/macos/Info.plist)
# The program does not tell in whose folders it was built.
mkdir -p "$target"
build_dir=$(cd "$target" && pwd -P)
cargo_home=${CARGO_HOME:-$HOME/.cargo}
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$PWD=firn"$'\x1f'"--remap-path-prefix=$cargo_home=cargo"$'\x1f'"--remap-path-prefix=$build_dir=build"
features=""
if [[ ${FIRN_PREVIEW:-} == 1 ]]; then features=rhythm; fi
cargo build --locked --release -p firn-app --bin firn-app --features="$features" --target-dir "$target"
name=Firn-Linux-$(uname -m)
bundle=dist/firn
binary=$bundle/bin/firn
[[ ! -L dist && ! -L "$bundle" ]]
rm -rf "$bundle"
rm -f "dist/$name.tar.gz" "dist/$name.tar.gz.sha256" "dist/$name.debug"

# The folders are those of ~/.local, so that it can also be unpacked there.
install -D -m 755 "$target/release/firn-app" "$binary"
install -Dm644 -t "$bundle/share/doc/firn" LICENSE NOTICE.md assets/audio/SOURCES.md
triple=$(rustc -vV | awk '/^host:/ {print $2}')
[[ "$triple" == *-linux-gnu ]]
python3 -IB packaging/notices.py "$triple" "$bundle/share/doc/firn/THIRD-PARTY-LICENSES.txt"
install -D -m 644 packaging/linux/firn.desktop "$bundle/share/applications/firn.desktop"
install -D -m 644 packaging/macos/Firn.svg "$bundle/share/icons/hicolor/scalable/apps/firn.svg"
# The line numbers stay here. The names stay in, for the log of a crash.
objcopy --only-keep-debug "$binary" "dist/$name.debug"
strip --strip-debug "$binary"
objcopy --add-gnu-debuglink="dist/$name.debug" "$binary"
for folder in "$HOME" "$PWD" "$build_dir" "$cargo_home"; do
    case "$folder" in ""|"/") continue ;; esac
    if LC_ALL=C grep -aFq -- "$folder/" "$binary"; then
        echo "A local path remains in the executable." >&2
        exit 1
    else
        [[ $? == 1 ]] || exit 1
    fi
done
libraries=$(ldd "$binary")
if grep "not found" <<<"$libraries"; then
    exit 1
fi
# Functions marked `w` are used only where they are there.
glibc=$(objdump -T "$binary" | grep -v ' w  ' | grep -o 'GLIBC_[0-9.]*' | sort -Vu | tail -1)

cat > "$bundle/README" <<END
Firn $version ($(date +%Y.%m.%d), $FIRN_COMMIT)

Start it with bin/firn. For an entry in the menu of the desktop, unpack it into
~/.local instead: tar -xzf $name.tar.gz -C ~/.local --strip-components=1 firn/bin firn/share
The menu shows it after the next login.

It needs ${glibc/_/ } or later, a driver for Vulkan, and X11 or a Wayland desktop with XWayland.
Settings and logs are in ~/.config/firn. If something goes wrong, the newest file in its
folder "sessions" says more.
END
tar -C dist --owner=0 --group=0 --sort=name -czf "dist/$name.tar.gz" firn
cd dist
sha256sum "$name.tar.gz" > "$name.tar.gz.sha256"
sha256sum -c "$name.tar.gz.sha256"
head -1 firn/README
echo "needs $glibc"
echo "$PWD/$name.tar.gz"
