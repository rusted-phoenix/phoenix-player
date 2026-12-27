<#
.SYNOPSIS
  Runs all Phoenix Player quality gates (Rust + Flutter).

.DESCRIPTION
  Checks Rust formatting, clippy (-D warnings), Rust unit/integration tests,
  Flutter static analysis, and Flutter widget/unit tests. Exits non-zero on
  the first failure.

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File tools\check.ps1
#>
param(
    [switch]$SkipRust,
    [switch]$SkipFlutter
)

$ErrorActionPreference = 'Stop'

# Ensure standard toolchain paths are visible in non-interactive shells.
foreach ($dir in @("$env:USERPROFILE\.cargo\bin", 'C:\dev\flutter\bin')) {
    if ((Test-Path $dir) -and -not (($env:Path -split ';') -contains $dir)) {
        $env:Path = "$dir;$env:Path"
    }
}

$repoRoot = Split-Path -Parent $PSScriptRoot

function Invoke-Step([string]$Name, [scriptblock]$Action) {
    Write-Host "`n=== $Name ===" -ForegroundColor Cyan
    & $Action
    if ($LASTEXITCODE -ne 0) {
        throw "$Name failed with exit code $LASTEXITCODE"
    }
}

Push-Location $repoRoot
try {
    # Rust keeps every old incremental cache; drop those unused for a week so
    # target\ does not grow without bound. Cargo rebuilds them when needed.
    $cutoff = (Get-Date).AddDays(-7)
    foreach ($inc in @('target\debug\incremental', 'target\release\incremental')) {
        Get-ChildItem -LiteralPath $inc -Directory -ErrorAction SilentlyContinue |
            Where-Object { $_.LastWriteTime -lt $cutoff } |
            ForEach-Object { Remove-Item -LiteralPath $_.FullName -Recurse -Force -ErrorAction SilentlyContinue }
    }

    if (-not $SkipRust) {
        Invoke-Step 'cargo fmt --check' { cargo fmt --all -- --check }
        Invoke-Step 'cargo clippy' { cargo clippy --workspace --all-targets -- -D warnings }
        # CI runs clippy on Linux. Android takes the same `unix, not macos` cfg branches, so
        # linting for it here catches code that is only used on Windows (dead_code on Linux).
        $sdk = if ($env:ANDROID_HOME) { $env:ANDROID_HOME } else { "$env:LOCALAPPDATA\Android\Sdk" }
        $ndkBin = Get-ChildItem "$sdk\ndk\*\toolchains\llvm\prebuilt\windows-x86_64\bin" -ErrorAction SilentlyContinue |
            Sort-Object FullName -Descending | Select-Object -First 1
        $hasTarget = (rustup target list --installed) -contains 'x86_64-linux-android'
        if ($ndkBin -and $hasTarget) {
            $env:CC_x86_64_linux_android = Join-Path $ndkBin 'x86_64-linux-android24-clang.cmd'
            $env:AR_x86_64_linux_android = Join-Path $ndkBin 'llvm-ar.exe'
            $env:CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER = $env:CC_x86_64_linux_android
            Invoke-Step 'cargo clippy (unix cfg, via Android)' {
                cargo clippy --workspace --all-targets --target x86_64-linux-android -- -D warnings
            }
        } else {
            Write-Host "`n(skipping unix-cfg clippy: needs the Android NDK and the x86_64-linux-android target)" -ForegroundColor Yellow
        }
        # iOS: most of the app's Rust needs Apple's C compiler, but the torrent network
        # crates are pure Rust and can be type-checked here. librqbit's socket helpers once
        # compiled for macOS but not iOS, which only showed up in the Release run.
        if ((rustup target list --installed) -contains 'aarch64-apple-ios') {
            Invoke-Step 'cargo check (iOS network crates)' {
                cargo check -p librqbit-dualstack-sockets -p librqbit-utp --target aarch64-apple-ios
            }
        } else {
            Write-Host "`n(skipping the iOS check: rustup target add aarch64-apple-ios)" -ForegroundColor Yellow
        }
        Invoke-Step 'cargo test' { cargo test --workspace }
        # Not a workspace member, but it holds our block scheduler and its tests.
        Invoke-Step 'cargo test (patched librqbit)' {
            Copy-Item (Join-Path $repoRoot 'Cargo.lock') (Join-Path $repoRoot 'patches\librqbit\Cargo.lock') -Force
            Push-Location (Join-Path $repoRoot 'patches\librqbit')
            try {
                cargo test --target-dir ../../target --lib `
                    --config "patch.crates-io.librqbit-utp.path='../librqbit-utp'" `
                    --config "patch.crates-io.librqbit-dualstack-sockets.path='../librqbit-dualstack-sockets'" `
                    -- piece_tracker pace streaming chunk_tracker dial_slots dead_addresses
            } finally {
                Pop-Location
            }
        }
        # Licenses (GPL-3.0 compatible only), security advisories, crate sources: deny.toml.
        if (Get-Command cargo-deny -ErrorAction SilentlyContinue) {
            Invoke-Step 'cargo deny' { cargo deny --log-level error check }
        } else {
            Write-Host "`n(skipping cargo deny: cargo install cargo-deny --locked)" -ForegroundColor Yellow
        }
    }

    if (-not $SkipFlutter) {
        Push-Location (Join-Path $repoRoot 'app')
        try {
            Invoke-Step 'flutter analyze' { flutter analyze }
            Invoke-Step 'flutter test' { flutter test }
            # What iPhones and Macs draw with, here in software: glass and hero pictures.
            Invoke-Step 'flutter test (Impeller)' { flutter test --enable-impeller test/redrawn_blur_test.dart test/melting_art_test.dart }
        } finally {
            Pop-Location
        }
    }

    Write-Host "`nAll checks passed." -ForegroundColor Green
} finally {
    Pop-Location
}
