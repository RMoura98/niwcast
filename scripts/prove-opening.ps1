# Films the launcher as it opens, over a plain window of the test's own, and checks that it opens as one piece: every frame
# is the finished launcher, only fainter, so nothing inside moves, comes late or is left from before. It saves the frames of each opening as one picture. Run it with Windows PowerShell.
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
  // Whether animations are on in Windows.
  public static bool WindowsAnimates() { var v = new int[1]; return SystemParametersInfo(0x1042, 0, v, 0) && v[0] != 0; }
  public List<Bitmap> Frames = new List<Bitmap>(); public List<long> Times = new List<long>();
  Thread thread; System.Diagnostics.Stopwatch clock;
  public long Now { get { return clock.ElapsedMilliseconds; } }
  public Film(int x, int y, int w, int h, int ms) {
    clock = System.Diagnostics.Stopwatch.StartNew();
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
  static int Mix(int plain, int end, double a) { int m = 0; for (int s = 0; s <= 16; s += 8) { int p = plain >> s & 255, e = end >> s & 255; m |= (int)Math.Round(p + (e - p) * a) << s; } return m; }
  // For each frame: its time, how solid the launcher is in percent, and how much of the frame isn't the last one at that strength, per thousand.
  public List<int[]> Measure() {
    var all = new List<int[]>(); int plain = Pixels(Frames[0])[0]; var last = Pixels(Frames[Frames.Count - 1]);
    double whole = 0; foreach (int c in last) whole += Far(c, plain);
    if (whole / last.Length < 90) return all;
    for (int f = 0; f < Frames.Count; f++) {
      var p = Pixels(Frames[f]); double some = 0; int off = 0;
      foreach (int c in p) some += Far(c, plain);
      double a = Math.Min(1, some / whole);
      for (int i = 0; i < p.Length; i++) if (Far(p[i], Mix(plain, last[i], a)) > 45) off++;
      all.Add(new int[] { (int)Times[f], (int)Math.Round(a * 100), (int)(1000L * off / p.Length) });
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
# Returns how many frames show the launcher fading in, and the most that was out of step in any frame, per thousand.
function Film-Opening($name) {
    if (-not (Wait-For { Target-Active } 3000)) { throw 'The plain window is not in front.' }
    $film = New-Object Film ($place.L - 40), ($place.T - 40), ($place.R - $place.L + 80), ($place.B - $place.T + 80), 1100
    Start-Sleep -Milliseconds 100; $pressed = $film.Now
    Press Alt Shift Space
    $film.Wait()
    $all = $film.Measure()
    if (-not $all.Count) { throw 'The launcher is not in the film.' }
    $first = 0; while ($all[$first][1] -lt 2) { $first++ }
    $film.Sheet([Math]::Max(0, $first - 1), (Join-Path $out "$name.png"))
    $solid = $first; while ($all[$solid][1] -lt 98) { $solid++ }
    $all[$first..([Math]::Min($all.Count - 1, $solid + 3))] | ForEach-Object { Note ("      {0,4} ms  {1,3}% solid, {2} per thousand out of step" -f ($_[0] - $all[$first][0]), $_[1], $_[2]) }
    Note "      seen $($all[$first][0] - $pressed) ms after the shortcut, complete after $($all[$solid][0] - $pressed) ms"
    Note "      saved $name.png"
    $back = 0; for ($i = 1; $i -lt $all.Count; $i++) { $back = [Math]::Max($back, $all[$i - 1][1] - $all[$i][1]) }
    @{ Back = $back; Fading = $solid - $first; Off = ($all | ForEach-Object { $_[2] } | Measure-Object -Maximum).Maximum }
}
function One-Piece($seen) { Check 'every frame is the finished launcher, only fainter' ($seen.Off -le 3) "at most $($seen.Off) per thousand out of step"; Check 'it never gets fainter again' ($seen.Back -le 2) "$($seen.Back)%" }

$animates = [Film]::WindowsAnimates()
Note "      Animations are on in Windows: $animates"
Part 'With animations' {
    Open-Panel; $script:place = [Win]::Frame((Named 'Niwcast')); Close-WithHotkey
    $seen = Film-Opening 'animated'
    $script:fading = $seen.Fading; One-Piece $seen
}
Part 'After a search' {
    Open-Panel; Send-Text 'proof'; Close-WithHotkey
    $seen = Film-Opening 'after-a-search'
    One-Piece $seen
    # The fade is so short that one film alone can miss it.
    if ($animates) { $script:fading += $seen.Fading; Check 'both fade in' ($script:fading -ge 1) "$script:fading frames" }
}
Part 'Without animations' {
    [void](Js $page "invoke('feature_call', { area: 'settings', method: 'setField', args: { area: 'general', key: 'animations', value: false } }).then(() => 1)")
    Start-Sleep -Milliseconds 500
    $seen = Film-Opening 'still'
    Check 'it appears at once' ($seen.Fading -eq 0) "$($seen.Fading) frames"; One-Piece $seen
}
Finish
