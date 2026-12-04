<#
.SYNOPSIS
  Downloads the pinned FFmpeg build that ships with the Windows app (cast conversion).

.DESCRIPTION
  Fetches one exact, versioned FFmpeg release (GPLv3 "full_build-shared" from gyan.dev's
  GitHub release mirror), checks its SHA-256 and keeps only what the app runs:
  ffmpeg.exe, ffprobe.exe, their DLLs and the license. The result goes to
  third_party\ffmpeg\windows-x64 (git-ignored); the Windows build copies that folder next
  to phoenix.exe as "ffmpeg\". Idempotent: does nothing when the pinned version is there.

  To move to a newer FFmpeg, change $Version, $Url and $Sha256 together.

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File tools\fetch-ffmpeg.ps1
#>
param([switch] $Force)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$Version = '9.1'
$Url = "https://github.com/GyanD/codexffmpeg/releases/download/$Version/ffmpeg-$Version-full_build-shared.zip"
$Sha256 = 'd010a19b78d5eae62dca8d4c7f195acd56dae8ed6fb85f72821edd9437da2898'
$SourceUrl = "https://ffmpeg.org/releases/ffmpeg-$Version.tar.xz"

$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$dest = Join-Path $root 'third_party\ffmpeg\windows-x64'
$stamp = Join-Path $dest 'VERSION'

if (-not $Force -and (Test-Path $stamp) -and ((Get-Content $stamp -Raw).Trim() -eq $Version) -and
    (Test-Path (Join-Path $dest 'ffmpeg.exe')) -and (Test-Path (Join-Path $dest 'ffprobe.exe'))) {
    Write-Host "FFmpeg $Version already in $dest"
    return
}

$tmp = Join-Path ([IO.Path]::GetTempPath()) "phoenix-ffmpeg-$([Guid]::NewGuid().ToString('N'))"
New-Item -ItemType Directory -Force -Path $tmp | Out-Null
try {
    $zip = Join-Path $tmp 'ffmpeg.zip'
    Write-Host "Downloading FFmpeg $Version ..."
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    Invoke-WebRequest -Uri $Url -OutFile $zip -UseBasicParsing
    $actual = (Get-FileHash -Algorithm SHA256 $zip).Hash.ToLowerInvariant()
    if ($actual -ne $Sha256) { throw "FFmpeg download checksum mismatch: got $actual, want $Sha256" }

    $unpacked = Join-Path $tmp 'x'
    Expand-Archive -Path $zip -DestinationPath $unpacked
    $top = Get-ChildItem $unpacked -Directory | Select-Object -First 1
    $bin = Join-Path $top.FullName 'bin'
    if (-not (Test-Path (Join-Path $bin 'ffmpeg.exe'))) { throw "No bin\ffmpeg.exe in the FFmpeg archive." }

    if (Test-Path $dest) { Remove-Item -Recurse -Force $dest }
    New-Item -ItemType Directory -Force -Path $dest | Out-Null
    Copy-Item (Join-Path $bin 'ffmpeg.exe'), (Join-Path $bin 'ffprobe.exe') -Destination $dest
    Get-ChildItem $bin -Filter '*.dll' | Copy-Item -Destination $dest
    $license = Join-Path $top.FullName 'LICENSE'
    if (Test-Path $license) { Copy-Item $license (Join-Path $dest 'LICENSE.txt') }
    @(
        "FFmpeg $Version (GPLv3 build, gyan.dev full_build-shared), used by Phoenix Player to",
        "convert videos for Chromecast and DLNA TVs that can't play the original file.",
        "",
        "Binaries: $Url",
        "Source code: $SourceUrl",
        "Build configuration: run 'ffmpeg -version' in this folder."
    ) | Set-Content -Encoding utf8 (Join-Path $dest 'README.txt')
    Set-Content -Encoding ascii -NoNewline -Path $stamp -Value $Version
    $size = (Get-ChildItem $dest | Measure-Object -Sum Length).Sum / 1MB
    Write-Host ("FFmpeg $Version ready in $dest ({0:N0} MB)" -f $size)
}
finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}
