# Launch only the local release build, with a new profile and in-memory secrets.
# Pass the returned Id to win-click.ps1 and win-capture.ps1 as -TestProcessId.
[CmdletBinding()]
param()
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$exe = (Resolve-Path -LiteralPath (Join-Path $root 'app\build\windows\x64\runner\Release\phoenix.exe')).Path
$tests = Join-Path $root 'target\phoenix-ui'
$profileDir = Join-Path $tests ([Guid]::NewGuid().ToString('N'))
[void](New-Item -ItemType Directory -Path $profileDir)
# Disable update prompts and use local-only fixtures, including during startup.
$state = '{"settings":{"check_for_updates":false,"custom_catalog_addon":"http://127.0.0.1:1","stream_addons":[],"subtitle_addons":[],"ui_language":"en"}}'
Set-Content -LiteralPath (Join-Path $profileDir 'phoenix_state.json') -Value $state -Encoding ASCII
$start = [Diagnostics.ProcessStartInfo]::new($exe)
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
