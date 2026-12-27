<#
.SYNOPSIS
  Windows: runs what the CI and Release workflows run, on this PC, before pushing, so a
  push doesn't come back red an hour later. Stops at the first failure.

.DESCRIPTION
  Steps, fastest first (names for -Skip):
    gates    tools\check.ps1: cargo fmt / clippy / test / deny, flutter analyze / test (ci.yml, called by release.yml)
    changelog  CHANGELOG.md has a section for app/pubspec.yaml's version          (release.yml changelog)
    windows  fetch-ffmpeg.ps1 + flutter build windows --release + libmpv test     (release.yml build-windows)
             + win-one-copy-check.ps1: only one copy ever works on a library (only here)
    android  flutter build apk --release --split-per-abi (arm, arm64)             (release.yml build-android)
    apple    tools\mac-vm-check.ps1 -Target both, in a local WSM macOS VM          (build-macos, build-ios)

  Android release builds need Gradle on JDK 21+ (Android Lint; CI uses 25). With an older
  `flutter config --jdk-dir` the script builds a debug APK instead and says so: that still
  compiles Kotlin, Gradle and the Rust library, but skips release lint and R8.
  The apple step needs macOS running in WSM with an app open; without WSM installed it is
  skipped with a note. Setting that up: docs/APPLE_BUILDS_ON_WINDOWS.md.

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File tools\pre-push-check.ps1
  powershell -ExecutionPolicy Bypass -File tools\pre-push-check.ps1 -Skip apple,android
  powershell -ExecutionPolicy Bypass -File tools\pre-push-check.ps1 -Release   # before tagging: changelog must exist
#>
param(
    [string[]]$Skip = @(),
    [switch]$Release
)

$ErrorActionPreference = 'Stop'
# `-File` hands "-Skip a,b" over as the single string "a,b": split and check by hand.
$steps = 'gates', 'changelog', 'windows', 'android', 'apple'
$Skip = @($Skip | ForEach-Object { $_ -split '[,\s]+' } | Where-Object { $_ })
foreach ($s in $Skip) {
    if ($steps -notcontains $s) { Write-Error "Unknown step '$s' in -Skip (steps: $($steps -join ', '))"; exit 2 }
}
foreach ($dir in @("$env:USERPROFILE\.cargo\bin", 'C:\dev\flutter\bin')) {
    if ((Test-Path $dir) -and -not (($env:Path -split ';') -contains $dir)) { $env:Path = "$dir;$env:Path" }
}
$repoRoot = Split-Path -Parent $PSScriptRoot
$gitBash = Join-Path $env:ProgramFiles 'Git\bin\bash.exe'   # `bash` in PowerShell is WSL's
$results = [System.Collections.Generic.List[string]]::new()
$warnings = [System.Collections.Generic.List[string]]::new()

function Invoke-Native([string]$Name, [scriptblock]$Action) {
    & $Action
    if ($LASTEXITCODE -ne 0) { throw "$Name failed (exit code $LASTEXITCODE)" }
}

function Invoke-Step([string]$Id, [string]$Title, [scriptblock]$Action) {
    if ($Skip -contains $Id) { $results.Add("SKIP  $Title"); return }
    Write-Host "`n##### $Title #####" -ForegroundColor Cyan
    $sw = [Diagnostics.Stopwatch]::StartNew()
    try { & $Action } catch {
        $results.Add("FAIL  $Title ($([int]$sw.Elapsed.TotalMinutes) min)")
        Write-Summary
        Write-Host "`n$($_.Exception.Message)" -ForegroundColor Red
        Write-Host "Fix this before pushing. Re-run with -Skip for steps already green." -ForegroundColor Red
        Pop-Location
        exit 1
    }
    $results.Add("OK    $Title ($([int]$sw.Elapsed.TotalMinutes) min)")
}

function Write-Summary {
    Write-Host "`n===== pre-push check =====" -ForegroundColor Cyan
    foreach ($r in $results) {
        $color = switch -Wildcard ($r) { 'OK*' { 'Green' } 'FAIL*' { 'Red' } default { 'DarkGray' } }
        Write-Host "  $r" -ForegroundColor $color
    }
    foreach ($w in $warnings) { Write-Host "  note: $w" -ForegroundColor Yellow }
}

function Get-FlutterJdkMajor {
    $line = flutter config --list 2>$null | Select-String 'jdk-dir:\s*(.+)$'
    $java = if ($line) { Join-Path $line.Matches[0].Groups[1].Value.Trim() 'bin\java.exe' }
            elseif ($env:JAVA_HOME) { Join-Path $env:JAVA_HOME 'bin\java.exe' } else { 'java' }
    $out = (& cmd /c "`"$java`" -version 2>&1") -join ' '
    if ($out -match 'version "(\d+)') { return [int]$Matches[1] }
    return 0
}

Push-Location $repoRoot

Invoke-Step 'gates' 'Rust + Flutter gates (tools\check.ps1)' {
    Invoke-Native 'check.ps1' { powershell -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'check.ps1') }
}

Invoke-Step 'changelog' 'Changelog section' {
    $line = Select-String -Path 'app\pubspec.yaml' -Pattern '^version:\s*(\d+\.\d+\.\d+)' | Select-Object -First 1
    if (-not $line) { throw 'No MAJOR.MINOR.PATCH version in app/pubspec.yaml' }
    $version = $line.Matches[0].Groups[1].Value
    & $gitBash tools/changelog-section.sh $version | Out-Null
    if ($LASTEXITCODE -ne 0) {
        if ($Release) { throw "CHANGELOG.md has no section for ${version}: a tag build would fail" }
        $warnings.Add("no CHANGELOG.md section for $version yet (fine until you tag a release)")
    } else { Write-Host "CHANGELOG.md has a section for $version" }
    $changelog = Get-Content CHANGELOG.md -Raw
    $openSection = $changelog -match ('(?m)^## \[' + [regex]::Escape($version) + '\] - Unreleased\s*$')
    if ($Release -and $openSection) {
        throw "CHANGELOG.md still marks $version as Unreleased: put the release date (UTC) in its heading"
    }
    $unreleased = $changelog -match '(?s)## \[Unreleased\]\s*\n\s*###'
    if (-not $unreleased -and -not $openSection) {
        $warnings.Add("CHANGELOG.md has no open section: user-visible changes need a line under '## [$version] - Unreleased' or '## [Unreleased]'")
    }
}

Invoke-Step 'windows' 'Windows release build and start' {
    Invoke-Native 'fetch-ffmpeg.ps1' { powershell -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'fetch-ffmpeg.ps1') }
    Push-Location app
    try {
        Invoke-Native 'flutter pub get' { flutter pub get }
        Invoke-Native 'flutter build windows' { flutter build windows --release }
        # The gates skip it while there is no Windows build to take libmpv from.
        Invoke-Native 'flutter test (real libmpv)' { flutter test test/start_over_test.dart }
    } finally { Pop-Location }
    Invoke-Native 'win-one-copy-check.ps1' { powershell -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'win-one-copy-check.ps1') }
}

Invoke-Step 'android' 'Android APK build' {
    $jdk = Get-FlutterJdkMajor
    Push-Location app
    try {
        if ($jdk -ge 21) {
            Invoke-Native 'flutter build apk' { flutter build apk --release --split-per-abi --target-platform android-arm,android-arm64 }
        } else {
            $warnings.Add("Android built as DEBUG: Flutter's JDK is $jdk, release lint needs 21+ " +
                '(winget install --exact Microsoft.OpenJDK.21, then flutter config --jdk-dir <path>)')
            Invoke-Native 'flutter build apk --debug' { flutter build apk --debug --split-per-abi --target-platform android-arm,android-arm64 }
        }
    } finally { Pop-Location }
}

$wsmKey = Join-Path $env:LOCALAPPDATA 'Programs\WSM\runtime\config\guest\id_ed25519'
if (-not ($Skip -contains 'apple') -and -not (Test-Path $wsmKey)) {
    $Skip += 'apple'
    $warnings.Add('macOS + iOS not checked: no WSM macOS VM here (docs/APPLE_BUILDS_ON_WINDOWS.md); CI will build them')
}
Invoke-Step 'apple' 'macOS + iOS builds (WSM macOS VM)' {
    Invoke-Native 'mac-vm-check' { & $gitBash tools/mac-vm-check.sh both }
}

Write-Summary
if ($Skip.Count) {
    Write-Host "`nThe steps that ran passed; skipped: $($Skip -join ', '). Run them too before pushing changes that touch them." -ForegroundColor Yellow
} else {
    Write-Host "`nAll steps passed: safe to push." -ForegroundColor Green
}
Pop-Location
exit 0
