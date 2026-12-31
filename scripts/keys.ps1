# Real key presses, mouse moves and window facts, for prove.ps1 and prove-windows.ps1.
if ($env:NIWCAST_TEST_KEYS) { . $env:NIWCAST_TEST_KEYS; return } # Another screen and keyboard, to try the scripts where there is no Windows.
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
public static class Win {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  [StructLayout(LayoutKind.Sequential)] struct KEY { public ushort vk, scan; public uint flags, time; public IntPtr extra; }
  [StructLayout(LayoutKind.Explicit, Size = 40)] struct INPUT { [FieldOffset(0)] public uint type; [FieldOffset(8)] public KEY key; }
  delegate bool Each(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(Each cb, IntPtr l);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr h, int a, out RECT r, int size);
  // Without the invisible border that GetWindowRect counts, so nothing behind the panel is pictured.
  public static RECT Frame(IntPtr h) { RECT r; if (DwmGetWindowAttribute(h, 9, out r, 16) != 0) GetWindowRect(h, out r); return r; }
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool GetCursorPos(out POINT p);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] static extern void mouse_event(uint f, int x, int y, uint d, IntPtr e);
  [DllImport("user32.dll")] static extern uint SendInput(uint n, INPUT[] i, int size);
  [DllImport("user32.dll")] public static extern bool IsZoomed(IntPtr h);
  [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int how);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, System.Text.StringBuilder s, int n);
  public static void Move(int x, int y) { Alone(); SetCursorPos(x, y); mouse_event(1, 0, 0, 0, IntPtr.Zero); Done(); }
  public static void Button(bool down) {
    // A button that is down is always let go again.
    if (down) { Alone(); POINT p; GetCursorPos(out p); Ours(WindowFromPoint(p)); }
    mouse_event(down ? 2u : 4u, 0, 0, 0, IntPtr.Zero); Done();
  }
  public static void Drag(int x, int y, int toX, int toY) {
    Move(x, y); System.Threading.Thread.Sleep(150); Button(true); System.Threading.Thread.Sleep(150);
    try { for (int i = 1; i <= 10; i++) { Move(x + (toX - x) * i / 10, y + (toY - y) * i / 10); System.Threading.Thread.Sleep(30); } }
    finally { Button(false); } System.Threading.Thread.Sleep(300);
  }
  // One of the program's visible windows, by its title.
  public static IntPtr Named(uint pid, string title) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((h, l) => { uint p; GetWindowThreadProcessId(h, out p); var s = new System.Text.StringBuilder(200);
      if (p != pid || !IsWindowVisible(h)) return true;
      GetWindowText(h, s, 200); if (s.ToString() != title) return true;
      found = h; return false; }, IntPtr.Zero);
    return found;
  }
  // The panel is Niwcast's only visible window of real size.
  public static IntPtr Panel(uint pid) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((h, l) => { uint p; RECT r; GetWindowThreadProcessId(h, out p);
      if (p == pid && IsWindowVisible(h) && GetWindowRect(h, out r) && r.R - r.L > 300) { found = h; return false; }
      return true; }, IntPtr.Zero);
    return found;
  }
  static INPUT Make(ushort vk, ushort scan, uint flags) {
    var i = new INPUT { type = 1 }; i.key.vk = vk; i.key.scan = scan; i.key.flags = flags; return i;
  }
  // Nothing is sent while a person uses the PC: any key or mouse move that didn't come from here ends the test.
  [StructLayout(LayoutKind.Sequential)] struct LAST { public uint size, time; }
  [DllImport("user32.dll")] static extern bool GetLastInputInfo(ref LAST l);
  [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(POINT p);
  // The clock GetLastInputInfo uses. Environment.TickCount leaves out the time the PC slept in PowerShell 7.
  [DllImport("kernel32.dll")] static extern uint GetTickCount();
  static uint own;
  static uint Last() { var l = new LAST { size = 8 }; GetLastInputInfo(ref l); return l.time; }
  public static double IdleSeconds() { return unchecked(GetTickCount() - Last()) / 1000.0; }
  // Tauri sends a key of its own to bring Niwcast's panel to the front, so only real keys and mouse moves count as a person.
  // These hooks see which are real. They keep the time and a count, never which key it was.
  delegate IntPtr Hook(int code, IntPtr w, IntPtr l);
  [StructLayout(LayoutKind.Sequential)] struct MSG { public IntPtr h; public uint m; public IntPtr w, l; public uint t; public POINT p; public uint x; }
  [DllImport("user32.dll", SetLastError = true)] static extern IntPtr SetWindowsHookEx(int id, Hook f, IntPtr module, uint thread);
  [DllImport("user32.dll")] static extern IntPtr CallNextHookEx(IntPtr h, int code, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] static extern int GetMessage(out MSG m, IntPtr h, uint from, uint to);
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern IntPtr GetModuleHandle(string name);
  static volatile uint person; static volatile int seen, watching;
  static readonly List<Hook> kept = new List<Hook>(); // Windows calls these, so they must not be cleaned up.
  static void Saw(uint flags, uint sent) { if ((flags & sent) == 0) person = GetTickCount(); seen++; }
  static void Watch() {
    // The flags are 8 bytes into KBDLLHOOKSTRUCT and 12 into MSLLHOOKSTRUCT.
    Hook keyboard = (c, w, l) => { if (c >= 0) Saw((uint)Marshal.ReadInt32(l, 8), 0x10); return CallNextHookEx(IntPtr.Zero, c, w, l); };
    Hook mouse = (c, w, l) => { if (c >= 0) Saw((uint)Marshal.ReadInt32(l, 12), 1); return CallNextHookEx(IntPtr.Zero, c, w, l); };
    lock (kept) { kept.Add(keyboard); kept.Add(mouse); }
    IntPtr here = GetModuleHandle(null);
    watching = SetWindowsHookEx(13, keyboard, here, 0) != IntPtr.Zero && SetWindowsHookEx(14, mouse, here, 0) != IntPtr.Zero ? 1 : -1;
    MSG m; while (watching == 1 && GetMessage(out m, IntPtr.Zero, 0, 0) > 0) { }
  }
  static void Listen() {
    if (watching == 0) {
      var t = new System.Threading.Thread(Watch) { IsBackground = true, Priority = System.Threading.ThreadPriority.Highest }; t.Start();
      for (int i = 0; watching == 0 && i < 100; i++) System.Threading.Thread.Sleep(20);
    }
    if (watching != 1) throw new Exception("SOMEONE might be using the PC: real keys can't be told apart, so nothing was sent");
  }
  public static void Begin() {
    Listen();
    own = person = GetTickCount();
  }
  public static void Alone() {
    if (watching != 1) throw new Exception("SOMEONE might be using the PC: Begin was not called");
    if (unchecked((int)(person - own)) > 0) throw new Exception("SOMEONE is using the PC");
  }
  // After moving the pointer: SetCursorPos may not be marked as sent by a program.
  static void Done() { System.Threading.Thread.Sleep(20); own = GetTickCount(); }
  // Windows drops a hook without a word when it is slow, as while pages load. Then a person would go unnoticed, so a new one is set, and
  // the test ends if anything came in after what it sent.
  static int again;
  static void Heard(int before, uint sent) {
    for (int i = 0; seen == before && i < 50; i++) System.Threading.Thread.Sleep(20);
    if (seen != before) return;
    if (++again > 10) throw new Exception("SOMEONE might be using the PC: the watch for real keys keeps stopping");
    watching = 0; Listen();
    if (unchecked((int)(Last() - sent)) > 50) throw new Exception("SOMEONE might be using the PC: the watch for real keys stopped for a moment");
  }
  [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr h, uint which);
  // Only windows of the program under test may get keys and clicks.
  public static uint Tested;
  public static void Ours(IntPtr h) {
    // What is under the pointer may be the web page's own window, which belongs to WebView2, inside Niwcast's.
    uint p; GetWindowThreadProcessId(GetAncestor(h, 2), out p);
    if (p != Tested) throw new Exception("NOT NIWCAST: another window would get this, so it was not sent");
  }
  public static void OursInFront() { Ours(GetForegroundWindow()); }
  static void Send(List<INPUT> l) { Alone(); int before = seen; SendInput((uint)l.Count, l.ToArray(), Marshal.SizeOf(typeof(INPUT))); uint sent = GetTickCount(); System.Threading.Thread.Sleep(20); Heard(before, sent); }
  public static void Chord(ushort[] keys) {
    var l = new List<INPUT>();
    foreach (var k in keys) l.Add(Make(k, 0, 0));
    for (int i = keys.Length - 1; i >= 0; i--) l.Add(Make(keys[i], 0, 2));
    Send(l);
  }
  public static void Text(string s) {
    var l = new List<INPUT>();
    foreach (var c in s) { l.Add(Make(0, c, 4)); l.Add(Make(0, c, 6)); }
    Send(l);
  }
  public static void Click(int x, int y) {
    Alone(); POINT p; GetCursorPos(out p); SetCursorPos(x, y);
    mouse_event(2, 0, 0, 0, IntPtr.Zero); mouse_event(4, 0, 0, 0, IntPtr.Zero);
    System.Threading.Thread.Sleep(80); SetCursorPos(p.X, p.Y); Done();
  }
}
'@
[void][Win]::SetProcessDPIAware()
$VK = @{ Alt = 0x12; Shift = 0x10; Ctrl = 0x11; Space = 0x20; Esc = 0x1B; Enter = 0x0D; Down = 0x28; Right = 0x27; K = 0x4B; P = 0x50; X = 0x58; F4 = 0x73; Win = 0x5B; Left = 0x25; F9 = 0x78; Tab = 0x09; F11 = 0x7A }

# Waits until nobody has touched the PC for a while, then starts a second program that ends the test after `$seconds`, or as soon as
# this script is gone for any reason. It stops only copies of Niwcast started from $exe since now, and what is listed in $others.
# The person's own copy, if it was running, is closed first, because it would hold the hotkey and keep what the test copies. It is started
# again at the end, hidden.
function Start-Watched([int]$seconds, [string]$exe, [string]$others) {
    if (-not $env:GITHUB_ACTIONS) {
        $end = (Get-Date).AddMinutes(20)
        # The later scripts of one round follow the first at once.
        $quiet = if ($env:NIWCAST_ROUND) { 3 } else { 60 }
        while ([Win]::IdleSeconds() -lt $quiet) {
            if ((Get-Date) -gt $end) { Write-Host 'Someone is using the PC. Nothing was shown or pressed.'; exit 9 }
            Start-Sleep 2
        }
    }
    $mine = @(Get-Process niwcast -ErrorAction SilentlyContinue)
    $again = "$($mine.Path | Where-Object { $_ } | Select-Object -First 1)"
    $mine | Stop-Process -Force
    Set-Content $others '' -Encoding ascii
    $code = @"
`$ErrorActionPreference = 'SilentlyContinue'
`$env:NIWCAST_DATA = `$null
`$from = Get-Date '$((Get-Date).ToString('o'))'
`$end = (Get-Date).AddSeconds($seconds)
while ((Get-Date) -lt `$end -and (Get-Process -Id $PID)) { Start-Sleep -Milliseconds 300 }
`$late = Get-Process -Id $PID
if (`$late) { Stop-Process -Id $PID -Force; Add-Content '$others.stopped' 'The test took too long and was ended.' }
Get-Content '$others' | Where-Object { `$_ } | ForEach-Object { Stop-Process -Id ([int]`$_) -Force }
1..5 | ForEach-Object {
    Get-Process niwcast | Where-Object { `$_.Path -eq '$exe' -and `$_.StartTime -ge `$from } | Stop-Process -Force
    Start-Sleep -Milliseconds 400
}
if ('$again') { Start-Process '$again' '--at-login' }
"@
    Start-Process powershell -WindowStyle Hidden -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-EncodedCommand', ([Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($code)))
    Start-Sleep -Milliseconds 1500
    [Win]::Begin()
}

function Save-Picture($r, $file) {
    $b = New-Object Drawing.Bitmap ($r.R - $r.L), ($r.B - $r.T)
    $g = [Drawing.Graphics]::FromImage($b); $g.CopyFromScreen($r.L, $r.T, 0, 0, $b.Size); $g.Dispose()
    $b.Save($file, [Drawing.Imaging.ImageFormat]::Png); $b.Dispose()
}
function Work-Area { [Windows.Forms.Screen]::PrimaryScreen.WorkingArea }
# A window of the test's own to paste into. It writes its text to $file, so nothing else is touched.
function Start-Target($file) {
    $code = @"
Add-Type -AssemblyName System.Windows.Forms
`$f = New-Object Windows.Forms.Form -Property @{ Text = 'Paste target'; Width = 420; Height = 160; StartPosition = 'CenterScreen' }
`$t = New-Object Windows.Forms.TextBox -Property @{ Dock = 'Fill'; Multiline = `$true }
`$t.Add_TextChanged({ [IO.File]::WriteAllText('$file', `$t.Text) })
`$f.Controls.Add(`$t); `$f.Add_Shown({ `$f.Activate(); `$t.Focus() }); [void]`$f.ShowDialog()
"@
    Start-Process (Get-Process -Id $PID).Path -PassThru -WindowStyle Hidden -ArgumentList '-NoProfile', '-STA', '-EncodedCommand', ([Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($code)))
}
