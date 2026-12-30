# The adapter supplies $stage, $commit, $phase and $expected for one executable.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
function Test-FirnInput([string] $file, [string] $expected) {
    $info = Get-Item -LiteralPath $file -Force
    if ($info.Attributes -band [IO.FileAttributes]::ReparsePoint) {throw 'Unexpected link'}
    if ((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -ne $expected) {throw 'Wrong binary'}
}
function Invoke-FirnCheck($name, $arguments, $seconds) {
    $dir = Join-Path $stage $name
    $null = New-Item -ItemType Directory -Path $dir
    $proc = [Diagnostics.Process]::new()
    $info = $proc.StartInfo
    $info.FileName = Join-Path $stage "$name.exe"
    $info.WorkingDirectory = $dir
    $info.Arguments = $arguments
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    foreach ($key in 'APPDATA','LOCALAPPDATA','USERPROFILE','TEMP','TMP') {
        $isolated = Join-Path $dir $key
        $null = New-Item -ItemType Directory -Path $isolated
        $info.EnvironmentVariables[$key] = $isolated
    }
    $info.EnvironmentVariables['HOME'] = $info.EnvironmentVariables['USERPROFILE']
    $info.EnvironmentVariables['XDG_CONFIG_HOME'] = $info.EnvironmentVariables['APPDATA']
    $info.RedirectStandardInput = $true
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    $started = $false
    try {
        $started = $proc.Start()
        if (!$started) {throw "Cannot start $name"}
        $proc.StandardInput.Close()
        $proc.PriorityClass = 'BelowNormal'
        $log = $proc.StandardOutput.ReadToEndAsync()
        $err = $proc.StandardError.ReadToEndAsync()
        if (!$proc.WaitForExit(1000*$seconds)) {throw "$name timed out"}
        $proc.WaitForExit()
        $log.Result | Set-Content -LiteralPath (Join-Path $dir 'stdout.txt')
        $err.Result | Set-Content -LiteralPath (Join-Path $dir 'stderr.txt')
        if ($proc.ExitCode -ne 0) {
            ($log.Result -split '\r?\n' | Select-Object -Last 100) | Write-Host
            ($err.Result -split '\r?\n' | Select-Object -Last 10) | Write-Host
            throw "$name exited with $($proc.ExitCode)"
        }
        return $log.Result
    } finally {
        if ($started -and !$proc.HasExited) { $proc.Kill(); [void] $proc.WaitForExit(8000) }
        $proc.Dispose()
    }
}

if ((Get-Item -LiteralPath $stage -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) {throw 'Unexpected stage'}
if ($phase -eq 'win-tests') {
    $checks = Join-Path $stage 'Checks.exe'
    Test-FirnInput $checks $expected
    Write-Output "Running desktop tests for $commit"
    $threads = if ([Environment]::ProcessorCount -ge 12) {3} else {2}
    $tests = Invoke-FirnCheck 'Checks' "--test-threads=$threads" 1200
    $summary = @($tests -split '\r?\n' | Where-Object {$_ -match '^test result: ok\. '})
    if ($summary.Count -ne 1) {throw 'Expected one desktop test suite'}
    Test-FirnInput $checks $expected
    Write-Output $summary[0]
    Write-Output "Verified $commit Windows tests"
    return
}
if ($phase -ne 'win-remote') {throw 'Unknown Windows phase'}
$game = Join-Path $stage 'Firn.exe'
Test-FirnInput $game $expected
$result = Invoke-FirnCheck 'Firn' '--scenario shell --clip --out shell --size 1280x720' 240
foreach ($marker in 'matched 1000 complete mountain snapshots','scenario shell completed cleanly','Saved 60 replay frames and restored the camera') {
    if (!$result.Contains($marker)) {throw "No proof of $marker"}
    Write-Output $marker
}
$frames = Join-Path $stage 'Firn\shell'
foreach ($shot in '01-title','02-parks','02-overview','05-ski','06-crash','10-replay','11-map','14-quit') {
    if ((Get-Item -LiteralPath (Join-Path $frames "$shot.png")).Length -lt 12000) {throw "Tiny frame $shot"}
}
$logs = @(Get-ChildItem -LiteralPath (Join-Path $frames 'logbook\sessions') -Filter 'session*.log' -File)
if ($logs.Count -ne 1 -or (Get-Content -LiteralPath $logs[0].FullName -TotalCount 1) -notmatch "commit=$commit ") {throw 'Wrong session revision'}
$movies = @(Get-ChildItem -LiteralPath $frames -Filter 'Firn-clip-*.mp4' -File)
if ($movies.Count -ne 1 -or $movies[0].Length -lt 4096) {throw 'Missing clip'}
Test-FirnInput $game $expected
Write-Output "Verified $commit on Windows"
