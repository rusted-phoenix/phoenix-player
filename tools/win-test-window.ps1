# Shared by the Windows test helpers. Never select a process by name or age.
$ErrorActionPreference = 'Stop'
if (-not ('PhoenixTestWindow' -as [type])) {
Add-Type @"
using System;
using System.Text;
using System.Runtime.InteropServices;
public sealed class PhoenixTestWindow {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  public delegate bool Callback(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(Callback cb, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr parent, Callback cb, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll")] static extern bool IsChild(IntPtr parent, IntPtr child);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr h, uint cmd);
  [DllImport("user32.dll")] static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] static extern IntPtr OpenInputDesktop(uint flags, bool inherit, uint access);
  [DllImport("user32.dll")] static extern bool CloseDesktop(IntPtr desktop);
  [DllImport("user32.dll")] static extern bool EnumDesktopWindows(IntPtr desktop, Callback cb, IntPtr l);
  public readonly IntPtr Top, View;
  public readonly RECT Frame, Client;
  readonly uint pid;
  readonly System.Diagnostics.Process process;

  bool Owns(IntPtr h, string name) {
    uint owner;
    if (h == IntPtr.Zero || GetWindowThreadProcessId(h, out owner) == 0 ||
        owner != pid || !IsWindowVisible(h)) return false;
    var s = new StringBuilder(128);
    return GetClassName(h, s, s.Capacity) > 0 && s.ToString() == name;
  }

  IntPtr Unique(IntPtr parent, string name) {
    IntPtr match = IntPtr.Zero;
    int count = 0;
    Callback visit = (h, l) => {
      if (Owns(h, name)) { count++; match = h; }
      return true;
    };
    if (parent == IntPtr.Zero) EnumWindows(visit, IntPtr.Zero);
    else EnumChildWindows(parent, visit, IntPtr.Zero);
    if (count != 1) throw new InvalidOperationException("Missing or ambiguous test window.");
    return match;
  }

  public PhoenixTestWindow(System.Diagnostics.Process verified) {
    SetProcessDPIAware();
    process = verified;
    if (process.HasExited) throw new InvalidOperationException("Test process exited.");
    pid = (uint)process.Id;
    Top = Unique(IntPtr.Zero, "FLUTTER_RUNNER_WIN32_WINDOW");
    View = Unique(Top, "FLUTTERVIEW");
    if (!GetWindowRect(Top, out Frame) || !GetWindowRect(View, out Client) ||
        Frame.R <= Frame.L || Frame.B <= Frame.T || Client.R <= Client.L || Client.B <= Client.T)
      throw new InvalidOperationException("Missing test window bounds.");
    Verify();
  }

  public void Verify() {
    RECT r, c;
    if (process.HasExited || !Owns(Top, "FLUTTER_RUNNER_WIN32_WINDOW") || !Owns(View, "FLUTTERVIEW") ||
        !IsChild(Top, View) || IsIconic(Top) || !GetWindowRect(Top, out r) || !Frame.Equals(r) ||
        !GetWindowRect(View, out c) || !Client.Equals(c))
      throw new InvalidOperationException("Test window changed or closed.");
  }

  public void Send(uint message, int x, int y, int wheel) {
    Verify();
    if (x < 0 || y < 0 || x >= Client.R-Client.L || y >= Client.B-Client.T)
      throw new ArgumentOutOfRangeException("Outside test window.");
    int sx = Client.L+x, sy = Client.T+y;
    if (sx < Client.L || sx >= Client.R || sy < Client.T || sy >= Client.B)
      throw new ArgumentOutOfRangeException("Outside Flutter view.");
    int a = message == 0x020A ? sx : sx-Client.L;
    int b = message == 0x020A ? sy : sy-Client.T;
    if (a < short.MinValue || a > short.MaxValue || b < short.MinValue || b > short.MaxValue)
      throw new ArgumentOutOfRangeException("Coordinates cannot be represented.");
    int flags = message == 0x020A ? wheel << 16 : message == 0x0201 ? 1 : 0;
    if (!PostMessage(View, message, (IntPtr)flags, (IntPtr)((b << 16) | (a & 65535))))
      throw new InvalidOperationException("Test window rejected input.");
  }

  // Check z-order without activating, moving or raising any window.
  public void VerifyUncovered() {
    Verify();
    // GDI reads the input desktop. Never fall through to a different one.
    IntPtr desktop = OpenInputDesktop(0, false, 0x0041);
    if (desktop == IntPtr.Zero) throw new InvalidOperationException("No input desktop.");
    bool onScreen = false;
    try {
      EnumDesktopWindows(desktop, (candidate, param) => {
        if (candidate == Top) onScreen = true;
        return !onScreen;
      }, IntPtr.Zero);
    } finally { CloseDesktop(desktop); }
    if (!onScreen) throw new InvalidOperationException("Test window is on a different desktop.");
    IntPtr h = Top;
    for (int i=0; i<4096; i++) {
      h = GetWindow(h, 3); // GW_HWNDPREV
      if (h == IntPtr.Zero) return;
      if (!IsWindowVisible(h) || IsIconic(h)) continue;
      RECT r;
      if (!GetWindowRect(h, out r) ||
          (r.L < Client.R && r.R > Client.L && r.T < Client.B && r.B > Client.T))
        throw new InvalidOperationException("Test window is covered.");
    }
    throw new InvalidOperationException("Unstable window list.");
  }
}
"@
}

function Get-PhoenixTestWindow {
    param([Parameter(Mandatory)][ValidateRange(1,2147483647)][int]$TestProcessId)
    $root = Split-Path -Parent $PSScriptRoot
    $tests = Join-Path $root 'target\phoenix-ui'
    $record = Get-Content -LiteralPath (Join-Path $tests "$TestProcessId.json") -Raw | ConvertFrom-Json
    $exe = (Resolve-Path -LiteralPath (Join-Path $root 'app\build\windows\x64\runner\Release\phoenix.exe')).Path
    $process = Get-Process -Id $TestProcessId -ErrorAction Stop
    if ($record.Id -ne $TestProcessId -or $process.HasExited -or $process.Path -ne $exe -or
        $process.StartTime.ToUniversalTime().Ticks.ToString() -ne $record.Started -or
        (Split-Path -Parent $record.Profile) -ne $tests -or
        (Split-Path -Leaf $record.Profile) -notmatch '^[a-f0-9]{32}$' -or
        !(Test-Path -LiteralPath $record.Profile -PathType Container)) {
        throw 'Not the isolated process started by win-test-start.ps1.'
    }
    [PhoenixTestWindow]::new($process)
}
