# $test = & .\tools\win-test-start.ps1
# .\tools\win-click.ps1 -TestProcessId $test.Id -X 300 -Y 100
# Coordinates are relative to the captured frame. No global input or cursor movement.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidateRange(1,2147483647)][int]$TestProcessId,
    [Parameter(Mandatory)][int]$X,
    [Parameter(Mandatory)][int]$Y,
    [ValidateRange(-100,100)][int]$Wheel = 0
)
. (Join-Path $PSScriptRoot 'win-test-window.ps1')
$window = Get-PhoenixTestWindow -TestProcessId $TestProcessId
$window.Send(0x0200, $X, $Y, 0)
Start-Sleep -Milliseconds 100
if ($Wheel -ne 0) {
    $step = [Math]::Sign($Wheel) * 120
    for ($i = 0; $i -lt [Math]::Abs($Wheel); $i++) {
        $window.Send(0x020A, $X, $Y, $step)
        Start-Sleep -Milliseconds 60
    }
} else {
    $window.Send(0x0201, $X, $Y, 0)
    Start-Sleep -Milliseconds 60
    $window.Send(0x0202, $X, $Y, 0)
}
