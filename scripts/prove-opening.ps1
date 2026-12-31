# Films the launcher as it opens, over a plain window of the test's own, and checks that it opens as one piece: once the window has its
# place and colour, nothing inside it still moves. It saves the frames of each opening as one picture. Run it with Windows PowerShell.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$exe = if ($env:NIWCAST_EXE) { $env:NIWCAST_EXE } else { Join-Path $root 'target\release\niwcast.exe' }
$out = Join-Path $root 'logs/opening'
$data = Join-Path $root 'logs/opening-data'
Remove-Item $out, $data -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $out, $data | Out-Null
$others = Join-Path $data 'others.txt'
$script:about = 'opening'
. (Join-Path $PSScriptRoot 'common.ps1')
. (Join-Path $PSScriptRoot 'page.ps1')
trap { $script:failed++; Note "STOP  $_"; Finish }
Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Threading;
public class Film {
  [DllImport("dwmapi.dll")] static extern int DwmFlush();
  [DllImport("user32.dll")] static extern bool SystemParametersInfo(uint what, uint n, int[] value, uint f);
  // Whether Windows animates windows as they open.
  public static bool WindowsAnimates() { var v = new int[] { 8, 0 }; return SystemParametersInfo(0x48, 8, v, 0) && v[1] != 0; }
  public List<Bitmap> Frames = new List<Bitmap>(); public List<long> Times = new List<long>();
  Thread thread;
  public Film(int x, int y, int w, int h, int ms) {
    var clock = System.Diagnostics.Stopwatch.StartNew();
    thread = new Thread(() => {
      while (clock.ElapsedMilliseconds < ms) {
        DwmFlush();
        var b = new Bitmap(w, h, PixelFormat.Format32bppRgb);
        using (var g = Graphics.FromImage(b)) g.CopyFromScreen(x, y, 0, 0, b.Size);
        Times.Add(clock.ElapsedMilliseconds); Frames.Add(b);
      }
    });
    thread.Priority = ThreadPriority.Highest; thread.Start();
  }
  public void Wait() { thread.Join(); }
  static int[] Pixels(Bitmap b) {
    var d = b.LockBits(new Rectangle(0, 0, b.Width, b.Height), ImageLockMode.ReadOnly, PixelFormat.Format32bppRgb);
    var p = new int[b.Width * b.Height]; Marshal.Copy(d.Scan0, p, 0, p.Length); b.UnlockBits(d); return p;
  }
  static int Far(int a, int b) { return Math.Abs((a & 255) - (b & 255)) + Math.Abs((a >> 8 & 255) - (b >> 8 & 255)) + Math.Abs((a >> 16 & 255) - (b >> 16 & 255)); }
  // For each frame: its time, the edges of what covers the plain window, and how much of it differs from the last frame, per thousand.
  public List<int[]> Measure() {
    var all = new List<int[]>(); int w = Frames[0].Width, h = Frames[0].Height;
    int plain = Pixels(Frames[0])[0]; var last = Pixels(Frames[Frames.Count - 1]);
    for (int f = 0; f < Frames.Count; f++) {
      var p = Pixels(Frames[f]); int l = w, t = h, r = 0, b = 0, off = 0;
      for (int y = 0; y < h; y++) for (int x = 0; x < w; x++) {
        int c = p[y * w + x];
        if (Far(c, plain) > 90) { if (x < l) l = x; if (x > r) r = x; if (y < t) t = y; if (y > b) b = y; }
        if (Far(c, last[y * w + x]) > 24) off++;
      }
      all.Add(new int[] { (int)Times[f], l, t, r, b, (int)(1000L * off / (w * h)) });
    }
    return all;
  }
  public void Sheet(int from, string file) {
    int n = Math.Min(16, Frames.Count - from), w = Frames[0].Width / 2, h = Frames[0].Height / 2;
    using (var s = new Bitmap(w * 4, (h + 18) * ((n + 3) / 4))) using (var g = Graphics.FromImage(s)) using (var font = new Font("Segoe UI", 10)) {
      g.Clear(Color.White); g.InterpolationMode = System.Drawing.Drawing2D.InterpolationMode.HighQualityBicubic;
      for (int i = 0; i < n; i++) {
        g.DrawString((Times[from + i] - Times[from]) + " ms", font, Brushes.Black, i % 4 * w, i / 4 * (h + 18));
        g.DrawImage(Frames[from + i], i % 4 * w, i / 4 * (h + 18) + 18, w, h);
      }
      s.Save(file, ImageFormat.Png);
    }
    foreach (var b in Frames) b.Dispose();
  }
}
'@

Start-Watched 120 $exe $others
$script:hotkey = 'Alt+Shift+Space'
. (Join-Path $PSScriptRoot 'made.ps1')
Add-Content $others $script:model.Id
$page = Start-Driven
[Win]::Tested = $script:proc.Id
# A plain window that fills the screen, so that only made-up content is filmed.
$code = @"
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
`$f = New-Object Windows.Forms.Form -Property @{ Text = 'Plain'; FormBorderStyle = 'None'; WindowState = 'Maximized'; ShowInTaskbar = `$false; BackColor = [Drawing.Color]::FromArgb(150, 180, 210) }
`$f.Add_Shown({ `$f.Activate() }); [void]`$f.ShowDialog()
"@
$script:target = Start-Process (Get-Process -Id $PID).Path -PassThru -WindowStyle Hidden -ArgumentList '-NoProfile', '-STA', '-EncodedCommand', ([Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($code)))
Add-Content $others $script:target.Id
if (-not (Wait-For { Target-Active } 10000)) { throw 'The plain window is not in front.' }

function Close-WithHotkey { Press Alt Shift Space; if (-not (Wait-For { Is-Closed })) { throw 'The hotkey did not close the launcher.' }; Start-Sleep -Milliseconds 700 }
# Returns how many frames came before the window had its place, and for how long the inside changed after that.
function Film-Opening($name) {
    if (-not (Wait-For { Target-Active } 3000)) { throw 'The plain window is not in front.' }
    $film = New-Object Film ($place.L - 40), ($place.T - 40), ($place.R - $place.L + 80), ($place.B - $place.T + 80), 1100
    Start-Sleep -Milliseconds 100
    Press Alt Shift Space
    $film.Wait()
    $all = $film.Measure(); $end = $all[$all.Count - 1]
    if ($end[3] -le $end[1]) { throw 'The launcher is not in the film.' }
    $first = 0; while ($all[$first][3] -le $all[$first][1]) { $first++ }
    $film.Sheet([Math]::Max(0, $first - 1), (Join-Path $out "$name.png"))
    $placed = $first; while (@(1..4 | Where-Object { [Math]::Abs($all[$placed][$_] - $end[$_]) -gt 2 }).Count) { $placed++ }
    # A blinking text cursor is far less than one in a thousand.
    $still = $all.Count - 1; while ($still -gt $placed -and $all[$still - 1][5] -lt 2) { $still-- }
    $all[$first..([Math]::Min($all.Count - 1, $still + 1))] | ForEach-Object { Note ("      {0,4} ms  {1},{2} to {3},{4}  {5} per thousand still to change" -f ($_[0] - $all[$first][0]), $_[1], $_[2], $_[3], $_[4], $_[5]) }
    Note "      saved $name.png"
    @{ Before = $placed - $first; After = $all[$still][0] - $all[$placed][0] }
}

$animates = [Film]::WindowsAnimates()
Note "      Windows animates windows here: $animates"
Part 'With animations' {
    Open-Panel; $script:place = [Win]::Frame((Named 'Niwcast')); Close-WithHotkey
    $seen = Film-Opening 'animated'
    if ($animates) { Check 'Windows animates the launcher' ($seen.Before -gt 0) "$($seen.Before) frames" }
    Check 'nothing inside moves on after the window' ($seen.After -le 60) "$($seen.After) ms"
}
Part 'After a search' {
    Open-Panel; Send-Text 'proof'; Close-WithHotkey
    $seen = Film-Opening 'after-a-search'
    Check 'the earlier search does not show for a moment' ($seen.After -le 60) "$($seen.After) ms"
}
Part 'Without animations' {
    [void](Js $page "invoke('feature_call', { area: 'settings', method: 'setField', args: { area: 'general', key: 'animations', value: false } }).then(() => 1)")
    Start-Sleep -Milliseconds 500
    $seen = Film-Opening 'still'
    Check 'it appears at once' ($seen.Before -eq 0 -and $seen.After -le 60) "$($seen.Before) frames, $($seen.After) ms"
}
Finish
