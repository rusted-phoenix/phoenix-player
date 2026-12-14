<#
.SYNOPSIS
  Installs everything needed to build Phoenix Player on Windows.

.DESCRIPTION
  Idempotent: re-running skips what is already installed. Safe to run
  unattended. Installs from official sources only:
    - Visual Studio 2022 Build Tools + "Desktop development with C++" (winget, Microsoft)
    - Rust via rustup, stable MSVC toolchain + Android targets (winget, rust-lang.org)
    - Flutter SDK, stable channel, into C:\dev\flutter (git, github.com/flutter)
    - Android: Microsoft OpenJDK 21 (winget) + Android SDK command-line tools,
      platform-tools and licenses (dl.google.com) into %LOCALAPPDATA%\Android\Sdk
  Gradle downloads the exact NDK / platform / build-tools versions it needs on
  the first Android build (the licenses accepted here allow that).

  UAC prompts appear for Build Tools and OpenJDK. Open a NEW terminal after the
  script finishes so PATH changes apply.

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File tools\setup-windows.ps1
  powershell -ExecutionPolicy Bypass -File tools\setup-windows.ps1 -SkipAndroid
#>
param(
    [switch]$SkipAndroid,
    [string]$FlutterDir = 'C:\dev\flutter'
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$winget = @('--exact', '--accept-package-agreements', '--accept-source-agreements', '--disable-interactivity')

function Write-Step($msg) { Write-Host "`n=== $msg ===" -ForegroundColor Cyan }

function Update-SessionPath {
    $env:Path = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' +
                [Environment]::GetEnvironmentVariable('Path', 'User')
}

function Add-UserPath($dir) {
    $current = [Environment]::GetEnvironmentVariable('Path', 'User')
    if (-not (($current -split ';') -contains $dir)) {
        [Environment]::SetEnvironmentVariable('Path', ($current.TrimEnd(';') + ';' + $dir), 'User')
    }
    Update-SessionPath
}

function Install-Winget($id, [string[]]$extra = @()) {
    $listed = winget list --id $id --exact --disable-interactivity 2>$null | Out-String
    if ($listed -match [regex]::Escape($id)) {
        Write-Host "$id already installed"
        return
    }
    winget install --id $id @winget @extra
    if ($LASTEXITCODE -ne 0) { throw "winget install $id failed with exit code $LASTEXITCODE" }
}

# 1. C++ build tools (needed by Rust MSVC and by Flutter Windows desktop)
Write-Step 'Visual Studio 2022 Build Tools (C++)'
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$hasVc = (Test-Path $vswhere) -and (& $vswhere -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath)
if ($hasVc) {
    Write-Host 'MSVC tools already installed'
} else {
    Install-Winget 'Microsoft.VisualStudio.2022.BuildTools' @('--override', '--wait --passive --norestart --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended')
}

# 2. Rust
Write-Step 'Rust (rustup)'
Update-SessionPath
if (-not (Get-Command rustup -ErrorAction SilentlyContinue)) {
    Install-Winget 'Rustlang.Rustup'
    Update-SessionPath
    if (-not (Get-Command rustup -ErrorAction SilentlyContinue)) { Add-UserPath "$env:USERPROFILE\.cargo\bin" }
}
rustup default stable-msvc
rustup component add clippy rustfmt
# For tools\check.ps1's iOS type check of the pure-Rust network crates.
rustup target add aarch64-apple-ios
if (-not $SkipAndroid) {
    rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android i686-linux-android
}

# 3. Flutter
Write-Step "Flutter SDK (stable) -> $FlutterDir"
if (-not (Test-Path "$FlutterDir\bin\flutter.bat")) {
    New-Item -ItemType Directory -Force (Split-Path $FlutterDir) | Out-Null
    git clone --depth 1 -b stable https://github.com/flutter/flutter.git $FlutterDir
    if ($LASTEXITCODE -ne 0) { throw 'git clone flutter failed' }
}
Add-UserPath "$FlutterDir\bin"
Add-UserPath "$env:LOCALAPPDATA\Pub\Cache\bin"
flutter config --no-analytics | Out-Null
dart --disable-analytics | Out-Null
flutter config --enable-windows-desktop | Out-Null
flutter precache --windows

# 4. Android
if (-not $SkipAndroid) {
    Write-Step 'Android (JDK 21 + SDK command-line tools)'
    Install-Winget 'Microsoft.OpenJDK.21'
    $jdk = Get-ChildItem 'C:\Program Files\Microsoft' -Directory -Filter 'jdk-21*' -ErrorAction SilentlyContinue | Sort-Object Name -Descending | Select-Object -First 1
    if ($jdk) {
        [Environment]::SetEnvironmentVariable('JAVA_HOME', $jdk.FullName, 'User')
        $env:JAVA_HOME = $jdk.FullName
    }

    $sdk = "$env:LOCALAPPDATA\Android\Sdk"
    $sdkmanager = "$sdk\cmdline-tools\latest\bin\sdkmanager.bat"
    if (-not (Test-Path $sdkmanager)) {
        # Find the current command-line tools zip from Google's repository manifest.
        [xml]$repo = (Invoke-WebRequest 'https://dl.google.com/android/repository/repository2-3.xml' -UseBasicParsing).Content
        $pkg = $repo.SelectNodes('//remotePackage') | Where-Object { $_.path -eq 'cmdline-tools;latest' } | Select-Object -First 1
        $zipName = ($pkg.archives.archive | Where-Object { $_.'host-os' -eq 'windows' }).complete.url
        $tmp = Join-Path $env:TEMP 'android-cmdline-tools'
        Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
        New-Item -ItemType Directory -Force $tmp | Out-Null
        Invoke-WebRequest "https://dl.google.com/android/repository/$zipName" -OutFile "$tmp\tools.zip" -UseBasicParsing
        Expand-Archive "$tmp\tools.zip" -DestinationPath $tmp
        New-Item -ItemType Directory -Force "$sdk\cmdline-tools" | Out-Null
        Move-Item "$tmp\cmdline-tools" "$sdk\cmdline-tools\latest"
        Remove-Item -Recurse -Force $tmp
    }
    [Environment]::SetEnvironmentVariable('ANDROID_HOME', $sdk, 'User')
    $env:ANDROID_HOME = $sdk
    Add-UserPath "$sdk\platform-tools"
    # Accept SDK licenses (needed so Gradle can fetch NDK/platforms on first build)
    $yes = ('y' + [Environment]::NewLine) * 30
    $yes | & $sdkmanager --licenses | Out-Null
    # Since 2026 sdkmanager is deprecated and only prints a notice; the new
    # `android` CLI (same folder) installs packages. Package ids use '/'.
    $androidCli = "$sdk\cmdline-tools\latest\bin\android.exe"
    # compileSdk 37 + NDK 30 are what app/android/app/build.gradle.kts pins; NDK 28.2 is
    # Flutter's default, still used by plugins such as jni. Gradle can't fetch them itself.
    $packages = @('platform-tools', 'platforms/android-36', 'platforms/android-37.0','build-tools/36.1.0',
        'ndk/28.2.13676358', 'ndk/30.0.16248370')
    if (Test-Path $androidCli) {
        foreach ($p in $packages) { & $androidCli --sdk=$sdk sdk install $p | Out-Null }
    } else {
        & $sdkmanager ($packages -replace '/', ';') | Out-Null
    }
    flutter config --android-sdk $sdk | Out-Null
    # Flutter can't find a JDK unless told (no Android Studio JBR here).
    if ($env:JAVA_HOME) { flutter config --jdk-dir $env:JAVA_HOME | Out-Null }
    $yes | flutter doctor --android-licenses | Out-Null
}

Write-Step 'Tools for this repo'
cargo install flutter_rust_bridge_codegen --locked

Write-Step 'FFmpeg for cast conversion (pinned, checksum-verified)'
& (Join-Path $PSScriptRoot 'fetch-ffmpeg.ps1')

Write-Step 'flutter doctor'
flutter doctor -v
Write-Host "`nDone. Open a NEW terminal so PATH / JAVA_HOME / ANDROID_HOME apply." -ForegroundColor Green
