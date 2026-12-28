# Builds Firn.exe with its icon, version and commit, and packs it. The program needs
# nothing beside it. Run it with: powershell -ExecutionPolicy Bypass -File packaging\windows\build.ps1
#
# Firn.ico comes from packaging/macos/Firn.icns, without the empty border.
$ErrorActionPreference = 'Stop'
Set-Location "$PSScriptRoot\..\.."

$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { "$PWD\target" }
# A copy without Git has to be told its commit.
if (-not $env:FIRN_COMMIT) { $env:FIRN_COMMIT = git rev-parse --short HEAD }
$plist = Get-Content -Raw packaging\macos\Info.plist
$version = [regex]::Match($plist, 'CFBundleShortVersionString</key>\s*<string>([\d.]+)<').Groups[1].Value
if (-not $env:FIRN_COMMIT -or -not $version) { throw 'No commit or no version' }
$build = "$version ($(Get-Date -Format yyyy.MM.dd), $env:FIRN_COMMIT)"
$name = 'Firn-Windows-x86_64'
New-Item -Force -ItemType Directory dist, $target | Out-Null

# What Windows shows of a program: its picture, and which build it is.
$numbers = ($version -replace '\.', ',') + ',0'
$icon = "$PWD\packaging\windows\Firn.ico" -replace '\\', '\\'
Set-Content -Encoding Unicode "$target\Firn.rc" @"
1 ICON "$icon"
1 VERSIONINFO
FILEVERSION $numbers
PRODUCTVERSION $numbers
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "FileDescription", "Firn"
      VALUE "ProductName", "Firn"
      VALUE "OriginalFilename", "Firn.exe"
      VALUE "FileVersion", "$version"
      VALUE "ProductVersion", "$build"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"@
$rc = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\rc.exe" | Select-Object -Last 1
if (-not $rc) { throw 'rc.exe is missing: it comes with the Windows SDK' }
& $rc /nologo /fo "$target\Firn.res" "$target\Firn.rc"
if ($LASTEXITCODE) { throw 'rc.exe failed' }

# The program does not tell in whose folders it was built.
$cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE\.cargo" }
$folders = "'--remap-path-prefix=$PWD=firn', '--remap-path-prefix=$cargo=cargo'"
# No terminal opens behind the game. `cargo build` still makes a program for terminals.
cargo --config "target.x86_64-pc-windows-msvc.rustflags=[$folders]" rustc --locked --release -p firn-app --bin firn-app --target-dir $target -- `
    -C "link-arg=$target\Firn.res" -C link-arg=/SUBSYSTEM:WINDOWS -C link-arg=/ENTRY:mainCRTStartup `
    -C "link-arg=/PDB:$PWD\dist\$name.pdb"
if ($LASTEXITCODE) { throw 'The build failed' }
Copy-Item "$target\release\firn-app.exe" dist\Firn.exe
$seen = (Get-Item dist\Firn.exe).VersionInfo.ProductVersion
if ($seen -ne $build) { throw "Firn.exe says it is '$seen', not '$build'" }

# Check the finished PE32+ header. Overriding Cargo's target flags can put the
# 1 MiB stack back, even though all the offscreen captures still pass.
& "$PSScriptRoot\check-stack.ps1" "$PWD\dist\Firn.exe"

$files = @("dist\Firn.exe", "LICENSE", "NOTICE.md", "assets\audio\SOURCES.md")
Compress-Archive -Force -LiteralPath $files -DestinationPath "dist\$name.zip"
$sum = (Get-FileHash -Algorithm SHA256 "dist\$name.zip").Hash.ToLower()
Set-Content -Path "dist\$name.zip.sha256" -Value "$sum  $name.zip`n" -Encoding Ascii -NoNewline
Write-Output "Firn $build" "$PWD\dist\$name.zip"
