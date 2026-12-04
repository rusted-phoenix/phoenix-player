<#
.SYNOPSIS
  Packages a Windows Release build into dist\: the portable zip and the
  Inno Setup installer.

.DESCRIPTION
  Copies the Visual C++ runtime DLLs next to phoenix.exe first (app-local
  deployment), because Flutter does not bundle them and a clean PC without the
  VC++ redistributable cannot start the app.

  Needs Visual Studio's C++ build tools (already required by Flutter) and, for
  the installer, Inno Setup 6: winget install JRSoftware.InnoSetup

.EXAMPLE
  cd app; flutter build windows --release --build-name 0.1.0 --build-number 100; cd ..
  powershell -ExecutionPolicy Bypass -File tools\package-windows.ps1 -Version 0.1.0
#>
param(
    [Parameter(Mandatory = $true)] [string] $Version,
    # Default: <repo>\dist (set below: $PSScriptRoot is empty in Windows PowerShell 5.1 defaults).
    [string] $OutDir = '',
    [switch] $SkipInstaller
)
$ErrorActionPreference = 'Stop'
if (-not $OutDir) { $OutDir = Join-Path $PSScriptRoot '..\dist' }

if ($Version -notmatch '^\d+\.\d+\.\d+$') {
    throw "Version must be MAJOR.MINOR.PATCH, got '$Version'."
}
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$release = Join-Path $root 'app\build\windows\x64\runner\Release'
if (-not (Test-Path (Join-Path $release 'phoenix.exe'))) {
    throw "No Release build in $release. Run 'flutter build windows --release' in app\ first."
}
# Cast conversion needs the bundled FFmpeg (ADR 0021); never ship a build without it.
if (-not (Test-Path (Join-Path $release 'ffmpeg\ffmpeg.exe'))) {
    throw "No ffmpeg\ffmpeg.exe in $release. Run tools\fetch-ffmpeg.ps1, then build again."
}

# 1. Visual C++ runtime, app-local.
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
if (-not (Test-Path $vswhere)) { throw "vswhere.exe not found; install the Visual Studio C++ build tools." }
$vs = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
$crt = Get-ChildItem -Path (Join-Path $vs 'VC\Redist\MSVC\*\x64\Microsoft.VC*.CRT') -Directory -ErrorAction SilentlyContinue |
    Sort-Object { [version]$_.Parent.Parent.Name } -Descending -ErrorAction SilentlyContinue |
    Select-Object -First 1
if (-not $crt) { throw "Visual C++ redistributable DLLs not found under $vs\VC\Redist\MSVC." }
$dlls = Get-ChildItem -Path $crt.FullName -Filter '*.dll' |
    Where-Object { $_.Name -match '^(msvcp140|vcruntime140|concrt140)' }
$dlls | Copy-Item -Destination $release -Force
Write-Host "Bundled $($dlls.Count) VC++ runtime DLLs from $($crt.FullName)"

# 2. Portable zip.
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path $OutDir).Path
$zip = Join-Path $OutDir 'Phoenix-windows-x64.zip'
Compress-Archive -Force -Path (Join-Path $release '*') -DestinationPath $zip
Write-Host "Wrote $zip"

# 3. Installer.
if ($SkipInstaller) { return }
$candidates = @(
    (Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 6\ISCC.exe'),
    (Join-Path $env:ProgramFiles 'Inno Setup 6\ISCC.exe'),
    (Join-Path $env:LOCALAPPDATA 'Programs\Inno Setup 6\ISCC.exe')
)
$iscc = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) {
    $cmd = Get-Command 'iscc' -ErrorAction SilentlyContinue
    if ($cmd) { $iscc = $cmd.Source }
}
if (-not $iscc) { throw "Inno Setup 6 not found. Install it with: winget install JRSoftware.InnoSetup" }
$iss = Join-Path $root 'app\windows\installer\phoenix.iss'
& $iscc /Qp "/DAppVersion=$Version" "/DSourceDir=$release" "/DOutputDir=$OutDir" $iss
if ($LASTEXITCODE -ne 0) { throw "ISCC failed with exit code $LASTEXITCODE." }
Write-Host "Wrote $(Join-Path $OutDir 'Phoenix-windows-x64-setup.exe')"
