# Check the main thread's stack reserve without launching the game.
param([Parameter(Mandatory)][string]$Exe)
$ErrorActionPreference = 'Stop'
$reader = [IO.BinaryReader]::new([IO.File]::OpenRead($Exe))
try {
    # DOS e_lfanew points to the PE signature and 20 byte COFF header.
    $reader.BaseStream.Position = 0x3c
    $pe = $reader.ReadUInt32()
    $reader.BaseStream.Position = $pe
    if ($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne 0x8664) {
        throw "Expected an x86-64 Windows executable at $Exe"
    }
    $optional = $pe + 24
    $reader.BaseStream.Position = $optional
    if ($reader.ReadUInt16() -ne 0x20b) { throw 'Expected a PE32+ optional header' }
    $reader.BaseStream.Position = $optional + 72
    $reserve = $reader.ReadUInt64()
    if ($reserve -lt 8MB) {
        throw "Main stack reserve is only $reserve bytes. Check .cargo/config.toml and RUSTFLAGS."
    }
    Write-Output "Main stack reserve $reserve bytes"
} finally {
    $reader.Dispose()
}
