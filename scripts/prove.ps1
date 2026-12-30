# Drives the built app with real key presses and saves what happened in logs\proof.
# It stops if Niwcast is not the active window, so keys never reach another app.
# Pictures show only Niwcast's own window. It opens Calculator and a small test window, and closes both.
# It uses its own settings and history in logs\proof-data, so nothing it copies lands in the person's history.
# Text on the clipboard is put back at the end. Anything else on it is lost, so it stops first.
param([string]$App = 'Calculator', [string]$AppProcess = 'CalculatorApp', [switch]$Browser)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$exe = Join-Path $root 'target\release\niwcast.exe'
$out = Join-Path $root 'logs\proof'
New-Item -ItemType Directory -Force $out | Out-Null
$report = Join-Path $out 'report.txt'
Set-Content $report "Niwcast proof $(Get-Date -Format s)" -Encoding utf8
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
$VK = @{ Alt = 0x12; Shift = 0x10; Ctrl = 0x11; Space = 0x20; Esc = 0x1B; Enter = 0x0D; Down = 0x28; Right = 0x27; K = 0x4B; P = 0x50; X = 0x58 }
$script:failed = 0

function Note($t) { Write-Host $t; Add-Content $report $t -Encoding utf8 }
function Check($name, [bool]$ok, $extra = '') {
    if (-not $ok) { $script:failed++ }
    Note ("{0}  {1} {2}" -f $(if ($ok) { 'PASS' } else { 'FAIL' }), $name, $extra)
}
function Panel { [Win]::Panel([uint32]$script:proc.Id) }
function Wait-For([scriptblock]$test, $ms = 3000) {
    $w = [Diagnostics.Stopwatch]::StartNew()
    while ($w.ElapsedMilliseconds -lt $ms) { if (& $test) { return $true }; Start-Sleep -Milliseconds 15 }
    return $false
}
function Is-Open { $h = Panel; $h -ne [IntPtr]::Zero -and [Win]::GetForegroundWindow() -eq $h }
function Is-Closed { (Panel) -eq [IntPtr]::Zero }
function Press { [Win]::Chord([uint16[]]($args | ForEach-Object { $VK[$_] })) }
function Guard { if (-not (Is-Open)) { $script:failed++; Note 'STOP  Niwcast is not the active window, so no keys were sent.'; Finish } }
function Send-Key { Guard; Press @args; Start-Sleep -Milliseconds 350 }
function Send-Text($t) { Guard; [Win]::Text($t); Start-Sleep -Milliseconds 450 }
# Enter on a result closes the panel.
function Send-Key-Closing {
    Guard; Press @args
    if (-not (Wait-For { Is-Closed })) { Check "$args closes the panel" $false; Finish }
}
function Press-Close { Guard; Press Esc; if (-not (Wait-For { Is-Closed })) { Check 'Esc closes the panel' $false; Finish } }
function Shot($name) {
    Guard
    $r = [Win]::Frame((Panel))
    $b = New-Object Drawing.Bitmap ($r.R - $r.L), ($r.B - $r.T)
    $g = [Drawing.Graphics]::FromImage($b)
    $g.CopyFromScreen($r.L, $r.T, 0, 0, $b.Size)
    $g.Dispose(); $b.Save((Join-Path $out "$name.png"), [Drawing.Imaging.ImageFormat]::Png); $b.Dispose()
    Note "      saved $name.png"
}
function Open-Panel {
    if (Is-Open) { return }
    # As slow as a person. Reopening within about 30 ms has its own check below.
    Start-Sleep -Milliseconds 300
    Press Alt Shift Space
    if (-not (Wait-For { Is-Open })) { Check 'hotkey opens the panel with the keyboard in it' $false; Finish }
    Start-Sleep -Milliseconds 350
}
function Finish {
    if ($script:target -and -not $script:target.HasExited) { $script:target.Kill() }
    if ($null -ne $script:clip) { Set-Clipboard -Value $script:clip }
    $script:proc | Stop-Process -Force -ErrorAction SilentlyContinue
    $log = Join-Path $data 'logs\niwcast.log'
    if (Test-Path $log) { Get-Content $log -Tail 80 | Set-Content (Join-Path $out 'app-log.txt') -Encoding utf8 }
    Note "$($script:failed) failed"
    # Niwcast runs again as before, with the person's own data.
    $env:NIWCAST_DATA = $null
    if ($wasRunning) { Start-Sleep -Milliseconds 700; Start-Process $exe }
    exit $script:failed
}

$mine = @(Get-Process niwcast -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe })
$wasRunning = $mine.Count -gt 0
$mine | Stop-Process -Force
$data = Join-Path $root 'logs\proof-data'
Remove-Item $data -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $data | Out-Null
# Only apps every Windows PC has, so the pictures show nothing about this one.
[IO.File]::WriteAllLines("$data\apps.txt", [string[]]('Calculator', 'Camera', 'Clock', 'File Explorer', 'Microsoft Edge', 'Notepad', 'Paint', 'Photos', 'Settings', 'Snipping Tool', 'Terminal', 'Weather'))
# The welcome guide would open over the checks.
New-Item -ItemType Directory -Force "$data\features\settings" | Out-Null
[IO.File]::WriteAllText("$data\features\settings\local.json", '{"onboarded":true}')
# Alt+Space may belong to another app on this PC.
[IO.File]::WriteAllText("$data\settings.json", '{"hotkey":"Alt+Shift+Space","defaults":2}')
$env:NIWCAST_DATA = $data
Start-Sleep -Milliseconds 500
$script:proc = Start-Process $exe -PassThru
Start-Sleep -Seconds 4
Check 'app is running' (-not $script:proc.HasExited)
if ($script:proc.HasExited) { Finish }
Check 'starts hidden' (Is-Closed)

$w = [Diagnostics.Stopwatch]::StartNew()
Press Alt Shift Space
Check 'hotkey opens the panel with the keyboard in it' (Wait-For { Is-Open }) "($($w.ElapsedMilliseconds) ms)"
Start-Sleep -Milliseconds 500
Shot '1-open'
Send-Text 'emo'; Shot '2-search'
Send-Key Esc; Check 'Esc clears the text first' (Is-Open)
Send-Key Ctrl K; Shot '3-actions'
Send-Key Esc; Check 'Esc closes the menu first' (Is-Open)
$r = [Win]::Frame((Panel))
[Win]::Click($r.L + 22, $r.B - 20); Start-Sleep -Milliseconds 400; Shot '4-menu'
Send-Key Esc
$w.Restart(); Guard; Press Esc
Check 'Esc closes the panel' (Wait-For { Is-Closed }) "($($w.ElapsedMilliseconds) ms)"
Press Alt Shift Space; Check 'hotkey opens it again' (Wait-For { Is-Open })
Start-Sleep -Milliseconds 300
Press Alt Shift Space; Check 'hotkey closes it too' (Wait-For { Is-Closed })

# From here on: search, calculator, pasting and launching.
$formats = @([Windows.Forms.Clipboard]::GetDataObject().GetFormats())
$script:clip = Get-Clipboard -Raw
if ($null -eq $script:clip -and $formats.Count) { $script:failed++; Note 'STOP  The clipboard holds a picture or files. Clear it and run this again.'; Finish }

Open-Panel
Send-Text '12*(3+4)'; Shot '5-calculator'
Send-Key-Closing Enter
Check 'Enter copies the answer' (Wait-For { (Get-Clipboard -Raw) -eq '84' })

# The first currency question fetches the rates, so give it a moment.
Open-Panel; Send-Text '12eur to nok'; Start-Sleep -Seconds 3; Shot '5b-currency'
Send-Key Esc; Send-Text 'bluetooth'; Shot '5c-windows-setting'
Send-Key Esc; Press-Close
Check 'exchange rates arrived' ((Get-Content (Join-Path $data 'logs\niwcast.log') -Raw) -match 'rates feed=Fiat bytes=\d+ read=true')

Open-Panel; Send-Text '#FF7F62'; Shot '5d-color'
Send-Key Esc; Press-Close

Open-Panel; Send-Text 'g rust traits'; Shot '6-quicklink'
if ($Browser) {
    Send-Key-Closing Enter
    Check 'Enter opens the quicklink' (Wait-For { (Get-Content (Join-Path $data 'logs\niwcast.log') -Raw) -match 'run kind=link action=open ok' })
    Start-Sleep -Seconds 2
} else { Send-Key Esc; Press-Close }

# A window of our own to paste into. It writes its text to a file, so nothing else is touched.
$typed = Join-Path $out 'pasted.txt'
Remove-Item $typed -ErrorAction SilentlyContinue
$code = @"
Add-Type -AssemblyName System.Windows.Forms
`$f = New-Object Windows.Forms.Form -Property @{ Text = 'Paste target'; Width = 420; Height = 160; StartPosition = 'CenterScreen' }
`$t = New-Object Windows.Forms.TextBox -Property @{ Dock = 'Fill'; Multiline = `$true }
`$t.Add_TextChanged({ [IO.File]::WriteAllText('$typed', `$t.Text) })
`$f.Controls.Add(`$t); `$f.Add_Shown({ `$f.Activate(); `$t.Focus() }); [void]`$f.ShowDialog()
"@
$script:target = Start-Process (Get-Process -Id $PID).Path -PassThru -WindowStyle Hidden -ArgumentList '-NoProfile', '-STA', '-EncodedCommand', ([Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($code)))
function Target-Active { $p = [uint32]0; [void][Win]::GetWindowThreadProcessId([Win]::GetForegroundWindow(), [ref]$p); $p -eq $script:target.Id }
function Pasted($text) { (Test-Path $typed) -and [IO.File]::ReadAllText($typed).Contains($text) }
if (-not (Wait-For { Target-Active } 8000)) { Check 'test window is active' $false; Finish }

Open-Panel; Send-Text 'search emoji'; Send-Key Enter; Start-Sleep -Milliseconds 400; Shot '7a-emoji-page'
Send-Key Ctrl P; Shot '7b-emoji-categories'
Send-Key Esc; Send-Text 'rocket'; Start-Sleep -Milliseconds 300; Shot '7-emoji'
Send-Key-Closing Enter
Check 'Enter pastes the emoji into the last window' (Wait-For { Pasted ([char]::ConvertFromUtf32(0x1F680)) })

foreach ($copy in 'A small, fast launcher for Windows.', 'https://github.com/abue-ammar/tinycast', '#FF7F62', '#9452FF') { Set-Clipboard $copy; Start-Sleep -Milliseconds 500 }
$sample = "Order $(Get-Random -Minimum 10000 -Maximum 99999) ships on Friday"
Set-Clipboard $sample; Start-Sleep -Milliseconds 500
Set-Clipboard 'Lunch on Thursday at 12:30?'; Start-Sleep -Milliseconds 500
if (-not (Wait-For { Target-Active })) { Check 'test window is active again' $false; Finish }
Open-Panel; Send-Text 'clipboard history'; Send-Key Enter; Start-Sleep -Milliseconds 400; Shot '8a-clipboard-page'
Send-Key Down; Send-Key Down; Shot '8b-clipboard-color'
Send-Key Ctrl P; Shot '8c-clipboard-types'
Send-Key Esc; Send-Text $sample; Shot '8-clipboard'
Send-Key-Closing Enter
Check 'an older copy pastes from clipboard history' (Wait-For { Pasted $sample })
$script:target.Kill()

# Private memory of Niwcast and every WebView2 process it started, with the panel hidden for a while.
Start-Sleep -Seconds 5
$all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, Name
$tree = [Collections.Generic.List[uint32]]::new(); $tree.Add([uint32]$script:proc.Id)
for ($i = 0; $i -lt $tree.Count; $i++) { $all | Where-Object { $_.ParentProcessId -eq $tree[$i] -and $_.Name -eq 'msedgewebview2.exe' } | ForEach-Object { $tree.Add($_.ProcessId) } }
$private = (Get-CimInstance Win32_PerfFormattedData_PerfProc_Process | Where-Object { $_.IDProcess -in $tree } | Measure-Object WorkingSetPrivate -Sum).Sum
Note ("MEMORY  {0:N0} MB private, in {1} processes, panel hidden. exe {2:N1} MB" -f ($private / 1MB), $tree.Count, ((Get-Item $exe).Length / 1MB))

$before = @(Get-Process $AppProcess -ErrorAction SilentlyContinue).Id
Start-Sleep -Milliseconds 500
Open-Panel; Send-Text $App; Shot '9-app'
Send-Key-Closing Enter
$opened = Wait-For { $script:new = @(Get-Process $AppProcess -ErrorAction SilentlyContinue | Where-Object { $_.Id -notin $before }); $script:new.Count -gt 0 } 10000
if ($before.Count) { Note "SKIP  $App was already open, so the launch can't be checked." }
else { Check "Enter launches $App" $opened; $script:new | Stop-Process -ErrorAction SilentlyContinue }

# The other looks, each with its own settings.
$file = Join-Path $data 'settings.json'
function Restart-App {
    $script:proc | Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 700
    $script:proc = Start-Process $exe -PassThru
    Start-Sleep -Seconds 3
}
foreach ($look in @(
    @{ name = '10-light'; appearance = 'light' },
    @{ name = '11-glass'; glass = $true },
    @{ name = '12-compact'; windowMode = 'compact' })) {
    $json = @{}
    foreach ($key in $look.Keys) { if ($key -ne 'name') { $json[$key] = $look[$key] } }
    [IO.File]::WriteAllText($file, ($json | ConvertTo-Json))
    Restart-App
    Open-Panel
    if ($look.name -eq '12-compact') {
        $r = [Win]::Frame((Panel)); Check 'compact mode opens as a slim bar' (($r.B - $r.T) -lt 90) "($($r.B - $r.T) px)"
        Shot '12-compact'
    }
    Send-Text 'calc'; Shot "$($look.name)-typed"
    if ($look.name -eq '12-compact') { $r = [Win]::Frame((Panel)); Check 'it grows while typing' (($r.B - $r.T) -gt 400) "($($r.B - $r.T) px)" }
    Send-Key Esc
    if ($look.name -eq '12-compact') { Send-Key Esc; $r = [Win]::Frame((Panel)); Check 'Esc shrinks it again' (($r.B - $r.T) -lt 90) }
    Press-Close
}
Finish
