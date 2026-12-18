# Launch only the local release build, with a new profile and in-memory secrets.
# Pass the returned Id to win-click.ps1 and win-capture.ps1 as -TestProcessId.
# -StateFile <file> starts the profile from that phoenix_state.json instead (synthetic
# library data; keep check_for_updates off in it). -AppArgs passes launch arguments
# such as '--open-movie','tt0000001'.
[CmdletBinding()]
param([string]$StateFile, [string[]]$AppArgs = @())
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$exe = (Resolve-Path -LiteralPath (Join-Path $root 'app\build\windows\x64\runner\Release\phoenix.exe')).Path
$tests = Join-Path $root 'target\phoenix-ui'
# Drop profiles of finished test runs (a played stream leaves gigabytes behind).
# A profile stays while its recorded process is alive; one without a record
# stays for 10 minutes, so a run that is just starting keeps its folder.
$live = @{}
foreach ($file in Get-ChildItem -LiteralPath $tests -Filter '*.json' -ErrorAction SilentlyContinue) {
    $old = Get-Content -LiteralPath $file.FullName -Raw | ConvertFrom-Json
    $running = Get-Process -Id $old.Id -ErrorAction SilentlyContinue
    if ($running -and $running.StartTime.ToUniversalTime().Ticks.ToString() -eq $old.Started) {
        $live[(Split-Path -Leaf $old.Profile)] = $true
    } else {
        Remove-Item -LiteralPath $file.FullName -Force
    }
}
foreach ($dir in Get-ChildItem -LiteralPath $tests -Directory -ErrorAction SilentlyContinue) {
    if ($dir.Name -match '^[a-f0-9]{32}$' -and !$live[$dir.Name] -and
        $dir.CreationTimeUtc -lt [DateTime]::UtcNow.AddMinutes(-10)) {
        Remove-Item -LiteralPath $dir.FullName -Recurse -Force
    }
}
$profileDir = Join-Path $tests ([Guid]::NewGuid().ToString('N'))
[void](New-Item -ItemType Directory -Path $profileDir)
# Disable update prompts and use local-only fixtures, including during startup.
$state = '{"settings":{"check_for_updates":false,"custom_catalog_addon":"http://127.0.0.1:1","stream_addons":[],"subtitle_addons":[],"ui_language":"en"}}'
if ($StateFile) { $state = Get-Content -LiteralPath $StateFile -Raw }
Set-Content -LiteralPath (Join-Path $profileDir 'phoenix_state.json') -Value $state -Encoding ASCII
$start = [Diagnostics.ProcessStartInfo]::new($exe)
# Windows PowerShell 5.1 has no ArgumentList: quote each argument.
$start.Arguments = ($AppArgs | ForEach-Object { '"' + ($_ -replace '"', '\"') + '"' }) -join ' '
$start.UseShellExecute = $false
$start.WorkingDirectory = Split-Path -Parent $exe
$start.EnvironmentVariables['PHOENIX_DATA_DIR'] = $profileDir
$start.EnvironmentVariables['PHOENIX_MPV_OPTS'] = 'ao=null'
$process = [Diagnostics.Process]::Start($start)
if (!$process -or $process.HasExited) { throw 'Test launch failed.' }
# Record the birth time so a reused PID cannot authorize a later process.
$record = [pscustomobject]@{
    Id = $process.Id
    Started = $process.StartTime.ToUniversalTime().Ticks.ToString()
    Profile = $profileDir
}
$record | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $tests "$($process.Id).json") -Encoding UTF8
$record
