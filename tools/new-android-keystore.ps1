<#
.SYNOPSIS
  Creates the Android release signing key once and prints what to put into the
  GitHub repository secrets.

.DESCRIPTION
  Every APK must be signed with the same key forever: Android only installs an
  update over an existing app when the signature matches. Back the keystore and
  its password up somewhere safe; losing it means users have to uninstall.

  keytool asks for the password itself. The keystore is PKCS12, where the key
  password is the store password, so ANDROID_KEY_PASSWORD and
  ANDROID_KEYSTORE_PASSWORD get the same value.

  The certificate name is just "Phoenix Player"; nothing personal goes in it.

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File tools\new-android-keystore.ps1
#>
param(
    [string] $OutFile = (Join-Path $env:USERPROFILE '.phoenix\phoenix-release.jks'),
    [string] $Alias = 'phoenix'
)
$ErrorActionPreference = 'Stop'

if (Test-Path $OutFile) {
    throw "$OutFile already exists. Never replace a release key that has signed published APKs."
}
$keytool = Get-Command 'keytool' -ErrorAction SilentlyContinue
if (-not $keytool -and $env:JAVA_HOME) {
    $candidate = Join-Path $env:JAVA_HOME 'bin\keytool.exe'
    if (Test-Path $candidate) { $keytool = Get-Item $candidate }
}
if (-not $keytool) { throw "keytool not found. Install a JDK (tools\setup-windows.ps1) or set JAVA_HOME." }
$keytoolPath = if ($keytool.Source) { $keytool.Source } else { $keytool.FullName }

New-Item -ItemType Directory -Force -Path (Split-Path $OutFile) | Out-Null
& $keytoolPath -genkeypair -storetype PKCS12 -keystore $OutFile -alias $Alias `
    -keyalg RSA -keysize 4096 -validity 10000 -dname 'CN=Phoenix Player'
if ($LASTEXITCODE -ne 0) { throw "keytool failed with exit code $LASTEXITCODE." }

$b64File = "$OutFile.base64.txt"
[IO.File]::WriteAllText($b64File, [Convert]::ToBase64String([IO.File]::ReadAllBytes($OutFile)))

Write-Host ''
Write-Host "Keystore: $OutFile"
Write-Host 'Back it up together with its password (password manager, offline copy).'
Write-Host ''
Write-Host 'GitHub: repository Settings > Secrets and variables > Actions > New repository secret'
Write-Host "  ANDROID_KEYSTORE_BASE64   = contents of $b64File"
Write-Host '  ANDROID_KEYSTORE_PASSWORD = the password you just chose'
Write-Host "  ANDROID_KEY_ALIAS         = $Alias"
Write-Host '  ANDROID_KEY_PASSWORD      = the same password'
Write-Host ''
Write-Host "Delete $b64File once the secret is saved."
