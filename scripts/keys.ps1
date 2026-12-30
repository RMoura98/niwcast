# Real key presses, mouse moves and window facts, for prove.ps1 and prove-windows.ps1.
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
  public static void Move(int x, int y) { SetCursorPos(x, y); mouse_event(1, 0, 0, 0, IntPtr.Zero); }
  public static void Button(bool down) { mouse_event(down ? 2u : 4u, 0, 0, 0, IntPtr.Zero); }
  public static void Drag(int x, int y, int toX, int toY) {
    Move(x, y); System.Threading.Thread.Sleep(150); Button(true); System.Threading.Thread.Sleep(150);
    for (int i = 1; i <= 10; i++) { Move(x + (toX - x) * i / 10, y + (toY - y) * i / 10); System.Threading.Thread.Sleep(30); }
    Button(false); System.Threading.Thread.Sleep(300);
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
  static void Send(List<INPUT> l) { SendInput((uint)l.Count, l.ToArray(), Marshal.SizeOf(typeof(INPUT))); }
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
    POINT p; GetCursorPos(out p); SetCursorPos(x, y);
    mouse_event(2, 0, 0, 0, IntPtr.Zero); mouse_event(4, 0, 0, 0, IntPtr.Zero);
    System.Threading.Thread.Sleep(80); SetCursorPos(p.X, p.Y);
  }
}
'@
[void][Win]::SetProcessDPIAware()
$VK = @{ Alt = 0x12; Shift = 0x10; Ctrl = 0x11; Space = 0x20; Esc = 0x1B; Enter = 0x0D; Down = 0x28; Right = 0x27; K = 0x4B; P = 0x50; X = 0x58; F4 = 0x73; Win = 0x5B; Left = 0x25 }
