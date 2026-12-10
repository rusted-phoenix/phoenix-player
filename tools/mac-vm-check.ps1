# PowerShell entry for tools/mac-vm-check.sh: the macOS/iOS compile check in a local WSM
# macOS VM (docs/APPLE_BUILDS_ON_WINDOWS.md). Runs Git Bash explicitly, since `bash` in
# PowerShell may be WSL's.
#   powershell -ExecutionPolicy Bypass -File tools\mac-vm-check.ps1 [-Target macos|ios|both]
#   powershell -ExecutionPolicy Bypass -File tools\mac-vm-check.ps1 -Target setup [-Xcode <path to .xip>]
param(
    [ValidateSet('macos', 'ios', 'both', 'setup')][string]$Target = 'both',
    [string]$Xcode
)
$gitBash = Join-Path $env:ProgramFiles 'Git\bin\bash.exe'
if (-not (Test-Path $gitBash)) { Write-Error "Git Bash not found at $gitBash (install Git for Windows)"; exit 1 }
$script = Join-Path $PSScriptRoot 'mac-vm-check.sh'
if ($Xcode) {
    if ($Target -ne 'setup') { Write-Error '-Xcode only goes with -Target setup'; exit 2 }
    if (-not (Test-Path -LiteralPath $Xcode -PathType Leaf)) { Write-Error "No file at $Xcode"; exit 2 }
    & $gitBash $script setup --xcode ((Resolve-Path $Xcode).Path -replace '\\', '/')
} else {
    & $gitBash $script $Target
}
exit $LASTEXITCODE
