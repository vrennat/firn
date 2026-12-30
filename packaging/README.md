# Native packages

Use a clean checkout of the commit being distributed and the toolchain pinned in
`rust-toolchain.toml`. The game version comes from `macos/Info.plist`. Each package
identifies the commit in the game and ships with a SHA-256 checksum alongside it.
For a source archive without Git metadata, set `FIRN_COMMIT` to the first eight
hexadecimal digits of the source commit before building.

## Preview builds

Set `FIRN_PREVIEW=1` for the entire packaging process, including notarization.
This adds [Afterglow](../docs/rhythm.md), includes the decoder notices and
marks screenshots with **Preview** beside the base version and commit. Leave
the variable unset for a standard build. Keep audio files out of both packages.
The desktop preview downloads and caches the two
[Seafarer recordings](../README.md#soundtrack) at runtime for slots without
a valid local pair. The standard build omits this feature.

## Credits

Packaging needs Python 3.9 or later with the standard library. Run
`cargo fetch --locked --target <triple>` before an offline build.
`notices.py` walks Cargo's resolved normal and build dependencies for
`firn-app` on the selected target. It also includes font, controller database,
and embedded library notices. Every package includes `LICENSE`, `NOTICE.md`,
`SOURCES.md` and `THIRD-PARTY-LICENSES.txt`. Keep them together.

Some crates leave their license files out of the published tarball. For those,
`licenses/sources.json` maps the revision in the crate's Cargo metadata to
a repository, exact crate versions and saved texts. Recheck these files at
the listed revision when updating dependencies. The Rust texts come from
`share/doc/rust/licenses` in the pinned compiler distribution.

## Mac

On an Apple silicon Mac with Xcode, run `bash packaging/macos/build.sh`.
The local ad-hoc signed app and ZIP in `dist/` are for development.

For distribution, store notarization credentials in the login keychain using
`xcrun notarytool store-credentials`. Set `FIRN_SIGNING_IDENTITY` to the Developer
ID Application identity and `FIRN_NOTARY_PROFILE` to the keychain profile name.
Then run `bash packaging/macos/notarize.sh` from the same checkout.
The script signs a copy with the hardened runtime and secure timestamp, waits
for Apple's acceptance, staples the ticket, rebuilds the ZIP and checks a
fresh extraction with codesign, stapler and Gatekeeper. Distribute only the
ZIP and checksum under `dist/public/`. Test the extracted app with a real
window, audio, controller and Host/Join before publishing.

## Windows x86-64

On Windows with the MSVC toolchain, Windows SDK and Python on PATH, run
`powershell -File packaging\windows\build.ps1`. For the GNU build on macOS
or Linux, install the matching Rust target and the MinGW-w64 cross tools
(`x86_64-w64-mingw32-*`). From the repository root, run

```sh
rustup target add x86_64-pc-windows-gnu
cargo fetch --locked --target x86_64-pc-windows-gnu
MINGW_COPYING=/path/to/mingw-w64/COPYING bash packaging/windows/build-gnu.sh
```

If the target is already installed in a separate matching Rust sysroot,
set `FIRN_WINDOWS_SYSROOT` to that directory. The GNU build uses a static
runtime. Both builds check the main thread's 8 MiB stack reserve, version
resource and icon, then verify each zipped file. Extract the ZIP into a new
directory on Windows and use `packaging/windows/smoke.ps1 -Exe` with the
extracted executable. Keep the debug symbols private.

## Windows on Steam

Steam can install the same five files that ship in the Windows ZIP. In
Steamworks, configure `Firn.exe` in the install root as the Windows launch
option. No launch arguments or Steam runtime integration are required.

To prepare a [closed Playtest](https://partner.steamgames.com/doc/features/playtest),
use the Playtest app and the Windows depot assigned to that app. Keep
signups hidden for a test by key. Never put an account or password in a script.

Leave the verified ZIP and its checksum together. Set `BUILD` to the exact
product version printed by the Windows packager, including the date and
commit. Run this command from the checkout with a fresh destination.

```sh
python3 -IB packaging/windows/steam.py dist/Firn-Windows-x86_64.zip "$BUILD" dist/steampipe
```

Without IDs this produces `.vdf.in` templates. Supply both `--app-id` and
`--depot-id` with their numeric values to generate usable scripts in a new
directory. The tool stages files locally and checks their hashes.

1. Verify `SHA256SUMS` in the staging directory against the files under `content/`.
2. In [SteamCMD](https://partner.steamgames.com/doc/sdk/uploading), run
   `run_app_build` with the absolute path to `scripts/preview.vdf`. Check
   that the preview in `output/` lists the executable and all four credit files.
3. When ready to upload, use `scripts/upload.vdf` instead. Neither script
   selects a live branch. Install the uploaded build through the Steam client
   on a clean Windows profile before inviting testers.

## Linux x86-64

On Linux with the ALSA and udev development headers, pkg-config and binutils,
run `bash packaging/linux/build.sh`. The archive includes a README with the
minimum glibc detected in the executable and the launch instructions.
Test `firn/bin/firn` after unpacking. Keep the detached debug file private.
