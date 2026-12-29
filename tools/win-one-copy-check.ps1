# Checks with real copies of the release build that only one of them ever works
# on a library (app/windows/runner/one_copy.cpp). Everything runs on a desktop
# of its own with new profiles, next to whatever else is open.
#   powershell -ExecutionPolicy Bypass -File tools\win-one-copy-check.ps1 [-Only closing,hung]
[CmdletBinding()]
param([string]$Bin, [string[]]$Only = @())
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (!$Bin) { $Bin = Join-Path $root 'app\build\windows\x64\runner\Release' }
$Bin = (Resolve-Path -LiteralPath $Bin).Path
$work = Join-Path $root "target\scratch\one-copy\$PID"
Add-Type @'
using System; using System.Collections.Generic; using System.Runtime.InteropServices;
using System.Security.AccessControl; using System.Security.Principal; using System.Text; using System.Threading;
public static class OneCopy {
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] struct Startup {
    public int size; public string r; public string desktop; public string title;
    public int x, y, w, h, cx, cy, fill, flags; public short show, r2; public IntPtr r3, i, o, e; }
  [StructLayout(LayoutKind.Sequential)] struct Started { public IntPtr process, thread; public int pid, tid; }
  delegate bool Visit(IntPtr window, IntPtr l);
  [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern IntPtr CreateDesktopW(string n, IntPtr a, IntPtr b, uint f, uint access, IntPtr s);
  [DllImport("user32.dll")] static extern bool EnumDesktopWindows(IntPtr desktop, Visit visit, IntPtr l);
  [DllImport("user32.dll")] static extern int GetWindowThreadProcessId(IntPtr h, out int pid);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassNameW(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowTextW(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern IntPtr GetDlgItem(IntPtr h, int id);
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool CreateProcessW(string exe, StringBuilder line, IntPtr p, IntPtr t, bool i, uint f, IntPtr e, string dir, ref Startup s, out Started o);
  [DllImport("ntdll.dll")] static extern int NtSuspendProcess(IntPtr p);
  [DllImport("ntdll.dll")] static extern int NtResumeProcess(IntPtr p);
  static readonly string Name = "phx_one_copy_" + System.Diagnostics.Process.GetCurrentProcess().Id;
  static readonly IntPtr Desktop = CreateDesktopW(Name, IntPtr.Zero, IntPtr.Zero, 0, 0x10000000, IntPtr.Zero);
  [StructLayout(LayoutKind.Sequential)] struct Label { public IntPtr sid; public int attributes; }
  [DllImport("advapi32.dll", SetLastError = true)] static extern bool OpenProcessToken(IntPtr p, uint access, out IntPtr token);
  [DllImport("advapi32.dll", SetLastError = true)] static extern bool DuplicateTokenEx(IntPtr token, uint access, IntPtr a, int level, int type, out IntPtr copy);
  [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool ConvertStringSidToSidW(string text, out IntPtr sid);
  [DllImport("advapi32.dll", SetLastError = true)] static extern bool SetTokenInformation(IntPtr token, int what, ref Label label, int size);
  [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool CreateProcessAsUserW(IntPtr token, string exe, StringBuilder line, IntPtr p, IntPtr t, bool i, uint f, IntPtr e, string dir, ref Startup s, out Started o);
  static void Check(bool ok, string what) { if (!ok) throw new Exception(what + " " + Marshal.GetLastWin32Error()); }
  // |lowly|: with fewer rights than the copy that is open, as next to one that
  // runs as administrator.
  public static System.Diagnostics.Process Start(string exe, string dir, string args, bool lowly) {
    var s = new Startup(); s.size = Marshal.SizeOf(typeof(Startup)); s.desktop = Name; Started o;
    var line = new StringBuilder("\"" + exe + "\" " + args);
    if (lowly) {
      IntPtr mine, token, sid;
      Check(OpenProcessToken(System.Diagnostics.Process.GetCurrentProcess().Handle, 0x2000000, out mine), "token");
      Check(DuplicateTokenEx(mine, 0x2000000, IntPtr.Zero, 2, 1, out token), "copy of the token");
      Check(ConvertStringSidToSidW("S-1-16-4096", out sid), "label");
      var label = new Label { sid = sid, attributes = 0x20 };
      Check(SetTokenInformation(token, 25, ref label, Marshal.SizeOf(typeof(Label)) + 12), "rights");
      Check(CreateProcessAsUserW(token, exe, line, IntPtr.Zero, IntPtr.Zero, false, 0, IntPtr.Zero, dir, ref s, out o), "start");
    } else {
      Check(CreateProcessW(exe, line, IntPtr.Zero, IntPtr.Zero, false, 0, IntPtr.Zero, dir, ref s, out o), "start");
    }
    var p = System.Diagnostics.Process.GetProcessById(o.pid); var keep = p.Handle; return p;
  }
  static List<IntPtr> Windows(int pid, string type) {
    var found = new List<IntPtr>();
    EnumDesktopWindows(Desktop, (h, l) => {
      int owner; GetWindowThreadProcessId(h, out owner); var name = new StringBuilder(64);
      if (owner == pid && GetClassNameW(h, name, 64) > 0 && name.ToString() == type) found.Add(h);
      return true;
    }, IntPtr.Zero);
    return found;
  }
  // The app's window, from the moment it exists: its engine then works on the library.
  public static bool Runs(int pid) { return Windows(pid, "FLUTTER_RUNNER_WIN32_WINDOW").Count > 0; }
  public static bool Shows(int pid) { return Windows(pid, "FLUTTER_RUNNER_WIN32_WINDOW").Exists(IsWindowVisible); }
  public static string Message(int pid) {
    foreach (var box in Windows(pid, "#32770")) {
      var text = new StringBuilder(500); GetWindowTextW(GetDlgItem(box, 0xFFFF), text, 500); return text.ToString();
    }
    return null;
  }
  public static void Answer(int pid, int button) { foreach (var box in Windows(pid, "#32770")) PostMessageW(box, 0x111, (IntPtr)button, IntPtr.Zero); }
  public static void Close(int pid) { foreach (var w in Windows(pid, "FLUTTER_RUNNER_WIN32_WINDOW")) PostMessageW(w, 0x112, (IntPtr)0xF060, IntPtr.Zero); }
  // The app's own close button, at the right end of its title bar.
  public static void ClickClose(int pid) {
    foreach (var w in Windows(pid, "FLUTTER_RUNNER_WIN32_WINDOW")) {
      var view = FindWindowExW(w, IntPtr.Zero, "FLUTTERVIEW", null); Box box; GetClientRect(view, out box);
      var scale = GetDpiForWindow(w) / 96.0;
      var at = (IntPtr)(((int)(40 * scale) << 16) | (box.right - (int)(66 * scale)));
      foreach (var m in new uint[] { 0x200, 0x201, 0x202 }) { PostMessageW(view, m, (IntPtr)(m == 0x201 ? 1 : 0), at); Thread.Sleep(60); }
    }
  }
  [StructLayout(LayoutKind.Sequential)] struct Box { public int left, top, right, bottom; }
  [DllImport("user32.dll")] static extern int GetDpiForWindow(IntPtr h);
  [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr h, out Box box);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindowExW(IntPtr parent, IntPtr after, string type, string title);
  [DllImport("kernel32.dll")] static extern IntPtr OpenThread(uint access, bool i, int id);
  [DllImport("kernel32.dll")] static extern int SuspendThread(IntPtr thread);
  // Stops all but the thread of the window, like a graphics driver that hangs.
  public static void Jam(System.Diagnostics.Process p) {
    int owner; var main = GetWindowThreadProcessId(Windows(p.Id, "FLUTTER_RUNNER_WIN32_WINDOW")[0], out owner);
    foreach (System.Diagnostics.ProcessThread t in p.Threads) if (t.Id != main) SuspendThread(OpenThread(2, false, t.Id));
  }
  public static void Suspend(System.Diagnostics.Process p) { NtSuspendProcess(p.Handle); }
  public static void Resume(System.Diagnostics.Process p) { NtResumeProcess(p.Handle); }
  // The names a runner gives this library: today's, and that of the first version.
  static string Hash(string text) {
    ulong hash = 14695981039346656037;
    unchecked { foreach (var b in Encoding.Unicode.GetBytes(text)) { hash ^= b; hash *= 1099511628211; } }
    return "PhoenixPlayer." + hash;
  }
  // Claims a library like a copy that has no window. Set the event to let go of it,
  // or let the thread end without a word, as in a crash.
  public static ManualResetEvent Hold(string folder, bool crash, bool foreign) {
    var release = new ManualResetEvent(false); var held = new ManualResetEvent(false);
    var thread = new Thread(() => {
      var claims = new List<Mutex>();
      foreach (var name in new[] { "Global\\" + Hash(folder.ToLowerInvariant()), Hash(folder) }) {
        bool made; var only = new MutexSecurity();
        only.AddAccessRule(new MutexAccessRule(new SecurityIdentifier(WellKnownSidType.LocalSystemSid, null), MutexRights.FullControl, AccessControlType.Allow));
        var claim = foreign ? new Mutex(true, name, out made, only) : new Mutex(true, name, out made);
        claims.Add(claim);
      }
      held.Set(); release.WaitOne();
      foreach (var claim in claims) { if (!crash) claim.ReleaseMutex(); }
      if (!crash) foreach (var claim in claims) claim.Dispose();
    });
    thread.IsBackground = true; thread.Start(); held.WaitOne(); return release;
  }
}
'@
$script:failed = 0
$script:mine = [Collections.Generic.List[object]]::new()
$exe = Join-Path $Bin 'phoenix.exe'

function New-Library {
    $dir = Join-Path $work ([Guid]::NewGuid().ToString('N').Substring(0, 8))
    [void](New-Item -ItemType Directory -Force -Path $dir)
    $state = '{"settings":{"check_for_updates":false,"custom_catalog_addon":"http://127.0.0.1:1","stream_addons":[],"subtitle_addons":[],"ui_language":"en"}}'
    Set-Content -LiteralPath (Join-Path $dir 'phoenix_state.json') -Value $state -Encoding ASCII
    $dir
}
function Start-Copy([string]$Library, [string]$Arguments = '', [switch]$Lowly) {
    $env:PHOENIX_DATA_DIR = $Library
    $env:PHOENIX_MPV_OPTS = 'ao=null'
    $copy = [OneCopy]::Start($exe, $Bin, $Arguments, $Lowly)
    $script:mine.Add($copy)
    $copy
}
# Waits until $Is is true, for $Seconds at most, and returns how long it took or -1.
function Wait-Until([double]$Seconds, [scriptblock]$Is) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while ($clock.Elapsed.TotalSeconds -lt $Seconds) {
        if (& $Is) { return $clock.ElapsedMilliseconds }
        Start-Sleep -Milliseconds 20
    }
    -1
}
function Runs($Copy) { !$Copy.HasExited -and [OneCopy]::Runs($Copy.Id) }
function Assert([bool]$Holds, [string]$What) {
    if ($Holds) { "    ok      $What" } else { "    FAILED  $What"; $script:failed++ }
}
function Stop-Mine {
    foreach ($copy in $script:mine) {
        if (!$copy.HasExited) { [OneCopy]::Resume($copy); $copy.Kill(); [void]$copy.WaitForExit(5000) }
        Remove-Item "$env:TEMP\com.alexmercerind.media_kit.NativeReferenceHolder.$($copy.Id)" -Force -ErrorAction SilentlyContinue
    }
    $script:mine.Clear()
}
function Open-First([string]$Library) {
    $first = Start-Copy $Library
    if ((Wait-Until 20 { !$first.HasExited -and [OneCopy]::Shows($first.Id) }) -lt 0) { throw 'The first copy shows no window.' }
    $first
}

$cases = [ordered]@{
    together = {
        $library = New-Library
        $copies = 1..8 | ForEach-Object { Start-Copy $library }
        $most = 0
        [void](Wait-Until 6 { $script:n = @($copies | Where-Object { Runs $_ }).Count; if ($n -gt $most) { Set-Variable most $n -Scope 1 }; $false })
        $left = @($copies | Where-Object { !$_.HasExited }).Count
        Assert ($n -eq 1 -and $left -eq 1) "eight starts at once: one copy is left ($left processes, $n windows)"
    }
    repeated = {
        $library = New-Library
        $first = Open-First $library
        $slowest = 0
        foreach ($i in 1..10) {
            $next = Start-Copy $library
            $took = Wait-Until 5 { $next.HasExited }
            if ($took -lt 0) { $slowest = 99999; break }
            $slowest = [Math]::Max($slowest, $took)
        }
        Assert ($slowest -lt 1500) "ten more starts leave at once (slowest $slowest ms)"
        Assert (Runs $first) 'the first copy still runs'
    }
    starting = {
        # The copy that has the library takes long to open its window.
        $library = New-Library
        $let = [OneCopy]::Hold($library, $false, $false)
        $second = Start-Copy $library
        $ran = Wait-Until 14 { Runs $second }
        Assert ($ran -lt 0) "a copy without a window for 14 s is not joined by a second one (ran after $ran ms)"
        $says = [OneCopy]::Message($second.Id)
        Assert ([bool]$says) "the second one says why: $says"
        [void]$let.Set()
        [OneCopy]::Answer($second.Id, 4)
        $took = Wait-Until 5 { Runs $second }
        Assert ($took -ge 0) "once the library is free, Retry starts it ($took ms)"
    }
    crashed = {
        $library = New-Library
        $let = [OneCopy]::Hold($library, $true, $false)
        $second = Start-Copy $library
        Start-Sleep -Milliseconds 1500
        Assert (!(Runs $second)) 'a start waits while the library is taken'
        [void]$let.Set()
        $took = Wait-Until 3 { Runs $second }
        Assert ($took -ge 0) "and runs when the other one crashes ($took ms)"
        $second.Kill(); [void]$second.WaitForExit(5000)
        $third = Start-Copy $library
        $took = Wait-Until 3 { Runs $third }
        Assert ($took -ge 0) "a killed copy is followed at once ($took ms)"
    }
    closing = {
        foreach ($gap in 0, 150, 600, 1500) {
            $library = New-Library
            $first = Open-First $library
            [OneCopy]::Close($first.Id)
            Start-Sleep -Milliseconds $gap
            $second = Start-Copy $library
            $both = $false
            $took = Wait-Until 12 { if ((Runs $second) -and !$first.HasExited) { Set-Variable both $true -Scope 1 }; (Runs $second) -and $first.HasExited }
            Assert ($took -ge 0 -and !$both) "started $gap ms after the first was closed: runs after it has ended ($took ms)"
            Stop-Mine
        }
        $library = New-Library
        $first = Open-First $library
        Start-Sleep -Milliseconds 1500
        [OneCopy]::ClickClose($first.Id)
        $second = Start-Copy $library
        $took = Wait-Until 12 { (Runs $second) -and $first.HasExited }
        Assert ($took -ge 0) "started right after a click on the close button: runs too ($took ms)"
    }
    stuck = {
        $library = New-Library
        $first = Open-First $library
        [OneCopy]::Jam($first)
        [OneCopy]::Close($first.Id)
        $second = Start-Copy $library
        $both = $false
        $took = Wait-Until 12 { if ((Runs $second) -and !$first.HasExited) { Set-Variable both $true -Scope 1 }; Runs $second }
        Assert ($took -ge 0 -and !$both) "a copy that hangs while it closes ends all the same, and the next one runs ($took ms)"
    }
    reopened = {
        # A start only shows the window. Closing it right after must not open it again.
        $library = New-Library
        $first = Open-First $library
        $second = Start-Copy $library
        Start-Sleep -Milliseconds 700
        [OneCopy]::Close($first.Id)
        [void](Wait-Until 8 { $first.HasExited })
        Start-Sleep -Milliseconds 2500
        Assert ($first.HasExited -and $second.HasExited) 'a window that is closed after a second start stays closed'
    }
    busy = {
        $library = New-Library
        $file = Join-Path $library 'Test film.torrent'
        Set-Content -LiteralPath $file -Value 'd4:infod6:lengthi1e4:name1:a12:piece lengthi16384e6:pieces20:aaaaaaaaaaaaaaaaaaaaee' -NoNewline -Encoding ASCII
        $first = Open-First $library
        [OneCopy]::Suspend($first)
        $second = Start-Copy $library "`"$file`""
        $ran = Wait-Until 7 { Runs $second }
        Assert ($ran -lt 0) "a copy that doesn't answer for 7 s is not joined by a second one (ran after $ran ms)"
        [OneCopy]::Resume($first)
        $took = Wait-Until 6 { $second.HasExited }
        Assert ($took -ge 0) "and takes the file when it answers again ($took ms)"
        Assert (Runs $first) 'it still runs'
    }
    hung = {
        $library = New-Library
        $first = Open-First $library
        [OneCopy]::Suspend($first)
        $second = Start-Copy $library "`"$library\film.torrent`""
        $ran = Wait-Until 14 { Runs $second }
        Assert ($ran -lt 0) "a copy that hangs is not joined by a second one (ran after $ran ms)"
        Assert ([bool][OneCopy]::Message($second.Id)) 'the second one says so'
        [OneCopy]::Answer($second.Id, 2)
        Assert ((Wait-Until 3 { $second.HasExited }) -ge 0) 'Cancel ends it'
        $third = Start-Copy $library
        [void](Wait-Until 14 { [bool][OneCopy]::Message($third.Id) })
        [OneCopy]::Resume($first); $first.Kill(); [void]$first.WaitForExit(5000)
        [OneCopy]::Answer($third.Id, 4)
        Assert ((Wait-Until 5 { Runs $third }) -ge 0) 'Retry starts it once the hanging one was ended'
    }
    foreign = {
        # Held by a copy that runs as administrator: this one may not even look at it.
        $library = New-Library
        $let = [OneCopy]::Hold($library, $false, $true)
        $second = Start-Copy $library
        $ran = Wait-Until 5 { Runs $second }
        Assert ($ran -lt 0) "a library that a copy with other rights has is left alone (ran after $ran ms)"
        [void]$let.Set()
        $took = Wait-Until 4 { Runs $second }
        Assert ($took -ge 0) "and taken once it is free ($took ms)"
    }
    rights = {
        $library = New-Library
        $first = Open-First $library
        $second = Start-Copy $library -Lowly
        $took = Wait-Until 5 { $second.HasExited }
        Assert ($took -ge 0) "a start with fewer rights than the open copy hands over to it ($took ms)"
        Assert (Runs $first) 'the first copy still runs'
    }
    names = {
        $library = New-Library
        $first = Open-First $library
        foreach ($name in $library.ToUpperInvariant(), "$library\", ($library -replace '\\', '/'), "$library\..\$(Split-Path -Leaf $library)") {
            $next = Start-Copy $name
            Assert ((Wait-Until 5 { $next.HasExited }) -ge 0) "the same folder by another name: $($name.Substring($work.Length - 3))"
        }
        # A library that doesn't exist yet, by way of a link to the folder it will be in.
        $link = Join-Path $work 'link'
        [void](New-Item -ItemType Junction -Path $link -Value $library)
        $one = Start-Copy "$link\new"
        [void](Wait-Until 5 { Runs $one })
        $two = Start-Copy "$library\new"
        Assert ((Wait-Until 5 { $two.HasExited }) -ge 0) 'a new library by way of a link and without it'
        $other = Start-Copy (New-Library)
        Assert ((Wait-Until 5 { Runs $other }) -ge 0) 'another library opens next to it'
        Assert (Runs $first) 'the first copy still runs'
    }
    arguments = {
        $library = New-Library
        $first = Open-First $library
        foreach ($line in '--open-movie tt0000101', '"C:\films\a.torrent" "C:\films\b.torrent"', 'C:\films\notes.txt') {
            $next = Start-Copy $library $line
            Assert ((Wait-Until 5 { $next.HasExited }) -ge 0) "no second copy for: $line"
        }
        Assert (Runs $first) 'the first copy still runs'
    }
}
if ($Only.Count -eq 1) { $Only = $Only[0].Split(',') }
$clock = [Diagnostics.Stopwatch]::StartNew()
try {
    foreach ($case in $cases.Keys) {
        if ($Only -and $Only -notcontains $case) { continue }
        "  $case"
        & $cases[$case]
        Stop-Mine
    }
} finally {
    Stop-Mine
    $env:PHOENIX_DATA_DIR = $null
    $link = Join-Path $work 'link'
    if (Test-Path -LiteralPath $link) { [IO.Directory]::Delete($link) }
    Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
}
"$script:failed failed, $([int]$clock.Elapsed.TotalSeconds) s"
if ($script:failed) { exit 1 }
