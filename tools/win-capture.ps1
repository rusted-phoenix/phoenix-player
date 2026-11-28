# Test helper (Windows). Usage: powershell -ExecutionPolicy Bypass -File tools\win-capture.ps1 -Out shot.png
# Raises phoenix.exe topmost for ~DelayMs WITHOUT taking focus, grabs the real DWM-composited
# pixels (CopyFromScreen), restores z-order. PrintWindow cannot see Flutter DX content - do not use it.
# Prints "center non-black N/M": share of lit pixels in the middle of the window (video check).
param([string]$Out = "$env:TEMP\phoenix-capture.png", [int]$DelayMs = 700)
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System; using System.Text; using System.Runtime.InteropServices;
public static class W {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  public delegate bool CB(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(CB cb, IntPtr l);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int cx, int cy, uint f);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  public static IntPtr FindFlutterWindow(uint pid) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((h, l) => {
      uint p; GetWindowThreadProcessId(h, out p);
      if (p == pid) {
        var sb = new StringBuilder(64); GetClassName(h, sb, 64);
        if (sb.ToString() == "FLUTTER_RUNNER_WIN32_WINDOW") { found = h; return false; }
      }
      return true;
    }, IntPtr.Zero);
    return found;
  }
}
"@
[void][W]::SetProcessDPIAware()
$p = Get-Process phoenix -ErrorAction Stop | Sort-Object StartTime -Descending | Select-Object -First 1
$hw = [W]::FindFlutterWindow([uint32]$p.Id)
if ($hw -eq [IntPtr]::Zero) { $hw = $p.MainWindowHandle }
if ($hw -eq [IntPtr]::Zero) { throw "no FLUTTER_RUNNER_WIN32_WINDOW found for phoenix" }
$r = New-Object W+RECT
[void][W]::GetWindowRect($hw, [ref]$r)
$w = $r.R - $r.L; $h = $r.B - $r.T
$bmp = New-Object System.Drawing.Bitmap $w, $h
$g = [System.Drawing.Graphics]::FromImage($bmp)
$fg = [W]::GetForegroundWindow()
[void][W]::SetWindowPos($hw, [IntPtr](-1), 0,0,0,0, 0x0013)  # TOPMOST, NOSIZE|NOMOVE|NOACTIVATE
Start-Sleep -Milliseconds $DelayMs
$g.CopyFromScreen($r.L, $r.T, 0, 0, $bmp.Size)
[void][W]::SetWindowPos($hw, [IntPtr](-2), 0,0,0,0, 0x0013)  # NOTOPMOST
if ($fg -ne $hw) { [void][W]::SetWindowPos($hw, $fg, 0,0,0,0, 0x0013) }
$bmp.Save($Out)
# Sample central 60% x 50% (video area, away from chrome)
$n = 0; $lit = 0
for ($y = [int]($h*0.25); $y -lt [int]($h*0.75); $y += 6) {
  for ($x = [int]($w*0.2); $x -lt [int]($w*0.8); $x += 6) {
    $c = $bmp.GetPixel($x, $y); $n++
    if (($c.R + $c.G + $c.B) -gt 45) { $lit++ }
  }
}
"window {0}x{1} at ({2},{3}); center non-black {4}/{5} ({6:P0}) -> {7}" -f $w, $h, $r.L, $r.T, $lit, $n, ($lit/$n), $Out
