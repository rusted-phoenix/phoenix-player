# .\tools\win-capture.ps1 -TestProcessId $test.Id -Out shot.png
# Capture only a verified, unobstructed test window. Never change z-order.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidateRange(1,2147483647)][int]$TestProcessId,
    [string]$Out = "$env:TEMP\phoenix-capture.png",
    [ValidateRange(0,10000)][int]$DelayMs = 700
)
. (Join-Path $PSScriptRoot 'win-test-window.ps1')
Add-Type -AssemblyName System.Drawing
$window = Get-PhoenixTestWindow -TestProcessId $TestProcessId
Start-Sleep -Milliseconds $DelayMs
$window.VerifyUncovered()
# Exclude the non-client frame and any transparent desktop drop shadow.
$r = $window.Client
$w = $r.R - $r.L
$h = $r.B - $r.T
$bmp = [Drawing.Bitmap]::new($w, $h)
try {
    $g = [Drawing.Graphics]::FromImage($bmp)
    try {
        $g.CopyFromScreen($r.L, $r.T, 0, 0, $bmp.Size)
    } finally { $g.Dispose() }
    $window.VerifyUncovered()
    $bmp.Save($Out, [Drawing.Imaging.ImageFormat]::Png)
    # Sample central 60% x 50% (video area, away from chrome)
    $n = 0; $lit = 0
    for ($y = [int]($h*0.25); $y -lt [int]($h*0.75); $y += 6) {
      for ($x = [int]($w*0.2); $x -lt [int]($w*0.8); $x += 6) {
        $c = $bmp.GetPixel($x, $y); $n++
        if (($c.R + $c.G + $c.B) -gt 45) { $lit++ }
      }
    }
    "Test capture {0}x{1}, center non-black {2}/{3} ({4:P0})" -f $w, $h, $lit, $n, ($lit/$n)
} finally { $bmp.Dispose() }
