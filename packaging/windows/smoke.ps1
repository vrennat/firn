# Drive the actual window callback, including the first mountain and the first
# skiing frames. The offscreen shell scenario does not enter this callback.
param([string]$Exe = "$PSScriptRoot\..\..\dist\Firn.exe")
$ErrorActionPreference = 'Stop'
$binary = (Resolve-Path -LiteralPath $Exe).ProviderPath
$scratch = Join-Path ([IO.Path]::GetTempPath()) ("Firn-smoke-" + [Guid]::NewGuid().ToString('N'))
$roaming = Join-Path $scratch 'Roaming'
$local = Join-Path $scratch 'Local'
$profileDir = Join-Path $roaming 'Firn'
New-Item -ItemType Directory -Path $profileDir, $local | Out-Null
# A non-interactive desktop does not send regular WM_PAINT events. This
# setting uses the game's continuous drawing loop, even on that desktop.
Set-Content -LiteralPath "$profileDir\settings.ron" -Encoding Ascii -Value '(vsync: Some(false), frame_rate: Unlimited)'

$game = [Diagnostics.Process]::new()
$game.StartInfo.FileName = $binary
$game.StartInfo.Arguments = '--mountain alderhorn --drop 8 --smoke 15'
$game.StartInfo.WorkingDirectory = $scratch
$game.StartInfo.UseShellExecute = $false
$game.StartInfo.EnvironmentVariables['APPDATA'] = $roaming
$game.StartInfo.EnvironmentVariables['LOCALAPPDATA'] = $local
$game.StartInfo.RedirectStandardOutput = $true
$game.StartInfo.RedirectStandardError = $true
try {
    if (-not $game.Start()) { throw 'Firn did not start' }
    $out = $game.StandardOutput.ReadToEndAsync()
    $err = $game.StandardError.ReadToEndAsync()
    if (-not $game.WaitForExit(90000)) {
        $game.Kill()
        $game.WaitForExit()
        throw 'The 15 second window test timed out after 90 seconds'
    }
    if ($game.ExitCode -ne 0) {
        throw ('Firn exited with 0x{0:X8}. {1}' -f $game.ExitCode, $err.Result)
    }
    $logs = @(Get-ChildItem -LiteralPath "$profileDir\sessions" -Filter 'session-*.log' -File)
    if ($logs.Count -ne 1) { throw "Expected one session, got $($logs.Count)" }
    $session = Get-Content -LiteralPath $logs[0].FullName -Raw
    if ($session -notmatch '(?s)key=screen value=Title .*key=screen value=Skiing .*end reason=clean ') {
        throw 'Expected the title, skiing and a clean exit in order'
    }
    # The frame report counts only time spent skiing after a two second warmup.
    if ($out.Result -notmatch '(?m)^[1-9][0-9]* frames,') {
        throw 'Firn did not report skiing frames'
    }
    Write-Output "Window reached the title and skiing, then quit cleanly." $out.Result
} catch {
    Write-Output "Test files kept at $scratch"
    throw
} finally {
    $game.Dispose()
}
Remove-Item -LiteralPath $scratch -Recurse -Force
