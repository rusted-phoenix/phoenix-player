# Test helper (Windows). Usage: powershell -ExecutionPolicy Bypass -File tools\win-click.ps1 -X 1173 -Y 801
# Clicks phoenix.exe at (X,Y) in win-capture.ps1 image coordinates by posting mouse messages to the
# FLUTTERVIEW child window (no focus steal). If controls are auto-hidden, the first click may only
# reveal them / hit the video canvas - click again.
# -Wheel N scrolls instead of clicking: N notches at (X,Y), negative = down (e.g. -Wheel -10).
# Flutter reads the scroll position from the real cursor (GetCursorPos), so -Wheel briefly parks
# the cursor over the window and restores it afterwards (~0.1 s per notch; still no focus steal).
param([int]$X, [int]$Y, [int]$Wheel = 0)
Add-Type @"
using System; using System.Text; using System.Runtime.InteropServices;
public static class C {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref POINT p);
  public delegate bool EP(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EP cb, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr p, EP cb, IntPtr l);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool GetCursorPos(out POINT p);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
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
[void][C]::SetProcessDPIAware()
$p = Get-Process phoenix | Sort-Object StartTime -Descending | Select-Object -First 1
$top = [C]::FindFlutterWindow([uint32]$p.Id)
if ($top -eq [IntPtr]::Zero) { $top = $p.MainWindowHandle }
$script:view = [IntPtr]::Zero
$cb = [C+EP]{ param($h,$l) $sb = New-Object System.Text.StringBuilder 64; [void][C]::GetClassName($h,$sb,64); if ($sb.ToString() -eq "FLUTTERVIEW") { $script:view = $h; return $false }; return $true }
[void][C]::EnumChildWindows($top, $cb, [IntPtr]::Zero)
$view = $script:view
if ($view -eq [IntPtr]::Zero) { "no FLUTTERVIEW child"; exit 1 }
$r = New-Object C+RECT; [void][C]::GetWindowRect($top, [ref]$r)
$o = New-Object C+POINT; [void][C]::ClientToScreen($view, [ref]$o)
$cx = $r.L + $X - $o.X; $cy = $r.T + $Y - $o.Y
$l = [IntPtr](($cy -shl 16) -bor ($cx -band 0xFFFF))
if ($Wheel -ne 0) {
  # WM_MOUSEWHEEL wants screen coordinates in lParam and the delta in the high word of wParam.
  $sx = $r.L + $X; $sy = $r.T + $Y
  $sl = [IntPtr](($sy -shl 16) -bor ($sx -band 0xFFFF))
  $saved = New-Object C+POINT; [void][C]::GetCursorPos([ref]$saved)
  [void][C]::SetCursorPos($sx, $sy)
  [void][C]::PostMessage($view, 0x0200, [IntPtr]0, $l)
  $step = if ($Wheel -lt 0) { -120 } else { 120 }
  for ($i = 0; $i -lt [Math]::Abs($Wheel); $i++) {
    [void][C]::PostMessage($view, 0x020A, [IntPtr](($step -band 0xFFFF) -shl 16), $sl)
    Start-Sleep -Milliseconds 60
  }
  Start-Sleep -Milliseconds 150
  [void][C]::SetCursorPos($saved.X, $saved.Y)
  "scrolled $Wheel notches at client ($cx,$cy)"; exit 0
}
[void][C]::PostMessage($view, 0x0200, [IntPtr]0, [IntPtr](((($cy-30) -shl 16) -bor (($cx-30) -band 0xFFFF))))
Start-Sleep -Milliseconds 150
[void][C]::PostMessage($view, 0x0200, [IntPtr]0, $l)
Start-Sleep -Milliseconds 150
[void][C]::PostMessage($view, 0x0201, [IntPtr]1, $l)
Start-Sleep -Milliseconds 60
[void][C]::PostMessage($view, 0x0202, [IntPtr]0, $l)
"clicked client ($cx,$cy)"
