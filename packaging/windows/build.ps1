# Builds Firn.exe with its icon, version and commit, and packs it. The program needs
# nothing beside it. Run it with: powershell -ExecutionPolicy Bypass -File packaging\windows\build.ps1
#
# Firn.ico comes from packaging/macos/Firn.icns, without the empty border.
$ErrorActionPreference = 'Stop'
Set-Location "$PSScriptRoot\..\.."

$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { "$PWD\target" }
# A copy without Git has to be told its commit.
if (-not $env:FIRN_COMMIT) { $env:FIRN_COMMIT = git rev-parse --short=8 HEAD }
$plist = Get-Content -Raw packaging\macos\Info.plist
$version = [regex]::Match($plist, 'CFBundleShortVersionString</key>\s*<string>([\d.]+)<').Groups[1].Value
if ($env:FIRN_COMMIT -notmatch '^[a-f0-9]{7,40}$' -or -not $version) { throw 'No commit or no version' }
$build = "$version ($(Get-Date -Format yyyy.MM.dd), $env:FIRN_COMMIT)"
$name = 'Firn-Windows-x86_64'
New-Item -Force -ItemType Directory dist, $target | Out-Null

# What Windows shows of a program: its picture, and which build it is.
$numbers = ($version -replace '\.', ',') + ',0'
$template = Get-Content -Raw -Encoding Ascii "$PSScriptRoot\Firn.rc.in"
$contents = $template.Replace('@ICON@', 'packaging/windows/Firn.ico').Replace('@NUMBERS@', $numbers)
$contents = $contents.Replace('@VERSION@', $version).Replace('@BUILD@', $build)
Set-Content -Encoding Unicode "$target\Firn.rc" $contents
$rc = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\rc.exe" | Select-Object -Last 1
if (-not $rc) { throw 'rc.exe is missing: it comes with the Windows SDK' }
& $rc /nologo /fo "$target\Firn.res" "$target\Firn.rc"
if ($LASTEXITCODE) { throw 'rc.exe failed' }

# The program does not tell in whose folders it was built.
$cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE\.cargo" }
$folders = "'--remap-path-prefix=$PWD=firn', '--remap-path-prefix=$cargo=cargo', '--remap-path-prefix=$target=build'"
# No terminal opens behind the game. `cargo build` still makes a program for terminals.
$features = if ($env:FIRN_PREVIEW -eq '1') { 'rhythm' } else { '' }
cargo --config "target.x86_64-pc-windows-msvc.rustflags=[$folders]" rustc --locked --release -p firn-app --bin firn-app "--features=$features" --target-dir $target -- `
    -C "link-arg=$target\Firn.res" -C link-arg=/SUBSYSTEM:WINDOWS -C link-arg=/ENTRY:mainCRTStartup `
    -C 'link-arg=/PDBALTPATH:%_PDB%' -C "link-arg=/PDB:$PWD\dist\$name.pdb"
if ($LASTEXITCODE) { throw 'The build failed' }
Copy-Item "$target\release\firn-app.exe" dist\Firn.exe
$seen = (Get-Item dist\Firn.exe).VersionInfo.ProductVersion
if ($seen -ne $build) { throw "Firn.exe says it is '$seen', not '$build'" }

# Check the finished PE32+ header. Overriding Cargo's target flags can put the
# 1 MiB stack back, even though all the offscreen captures still pass.
& "$PSScriptRoot\check-stack.ps1" "$PWD\dist\Firn.exe"

python -IB packaging/notices.py x86_64-pc-windows-msvc dist/THIRD-PARTY-LICENSES.txt
if ($LASTEXITCODE) { throw 'Could not generate the license file' }
python -IB packaging/windows/package.py "$build"
if ($LASTEXITCODE) { throw 'Could not verify the executable and ZIP' }
