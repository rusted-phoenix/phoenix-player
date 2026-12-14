<#
.SYNOPSIS
  Creates the update signing key once and prints its public half.

.DESCRIPTION
  In-app updates (Windows installer, Android APK, macOS Sparkle) only install files
  whose list of checksums is signed with this Ed25519 key. The private key goes into
  the GitHub repository secret UPDATE_SIGNING_KEY (the whole PEM file, including the
  BEGIN/END lines). The public key printed at the end is the one built into the app:
  UPDATE_PUBLIC_KEY in crates/phoenix-update/src/lib.rs and SUPublicEDKey in
  app/macos/Runner/Info.plist.

  Back the key up next to the Android keystore. Losing it means installed apps can no
  longer verify updates and users have to update by hand once.

  Needs OpenSSL 3 (Git for Windows ships one).

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File tools\new-update-key.ps1
#>
param(
    [string] $OutFile = (Join-Path $env:USERPROFILE '.phoenix\update-signing-key.pem')
)
$ErrorActionPreference = 'Stop'

if (Test-Path $OutFile) {
    throw "$OutFile already exists. Never replace a key that has signed published updates."
}
$openssl = Get-Command 'openssl' -ErrorAction SilentlyContinue
if (-not $openssl) {
    foreach ($candidate in @(
            (Join-Path $env:ProgramFiles 'Git\usr\bin\openssl.exe'),
            (Join-Path $env:ProgramFiles 'Git\mingw64\bin\openssl.exe'))) {
        if (Test-Path $candidate) { $openssl = Get-Item $candidate; break }
    }
}
if (-not $openssl) { throw 'openssl not found. Install Git for Windows or OpenSSL 3.' }
$opensslPath = if ($openssl.Source) { $openssl.Source } else { $openssl.FullName }

New-Item -ItemType Directory -Force -Path (Split-Path $OutFile) | Out-Null
& $opensslPath genpkey -algorithm ed25519 -out $OutFile
if ($LASTEXITCODE -ne 0) { throw "openssl genpkey failed with exit code $LASTEXITCODE." }

# The DER public key ends with the raw 32-byte key; apps and Sparkle want it base64.
$der = Join-Path ([System.IO.Path]::GetTempPath()) ("phoenix-update-pub-" + [guid]::NewGuid() + '.der')
try {
    & $opensslPath pkey -in $OutFile -pubout -outform DER -out $der
    if ($LASTEXITCODE -ne 0) { throw "openssl pkey failed with exit code $LASTEXITCODE." }
    $bytes = [System.IO.File]::ReadAllBytes($der)
    $raw = $bytes[($bytes.Length - 32)..($bytes.Length - 1)]
    $public = [Convert]::ToBase64String([byte[]]$raw)
} finally {
    Remove-Item -Force -ErrorAction SilentlyContinue $der
}

Write-Host ''
Write-Host "Private key: $OutFile"
Write-Host '  -> GitHub repository secret UPDATE_SIGNING_KEY = the whole file content.'
Write-Host ''
Write-Host "Public key:  $public"
Write-Host '  -> UPDATE_PUBLIC_KEY (crates/phoenix-update) and SUPublicEDKey (macOS Info.plist).'
