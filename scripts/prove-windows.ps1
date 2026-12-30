# Checks Niwcast's own title bar, its dialogs, the welcome guide and the Alt+Space fallback with a real mouse and keyboard.
# On a person's PC it starts only after nobody touched it for a minute, stops at the first key or mouse move that isn't its own, and is
# ended by a second program after four minutes at most. It pictures only Niwcast's windows there, and the whole screen on the cloud machine.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$exe = Join-Path $root 'target\release\niwcast.exe'
$out = Join-Path $root 'logs\windows'
$data = Join-Path $root 'logs\windows-data'
Remove-Item $out, $data -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $out, "$data\features\settings" | Out-Null
$report = Join-Path $out 'report.txt'
Set-Content $report "Niwcast windows $(Get-Date -Format s), Windows $([Environment]::OSVersion.Version)" -Encoding utf8
. (Join-Path $PSScriptRoot 'keys.ps1')
$script:failed = 0
$others = Join-Path $data 'others.txt'
$script:settings = $null

function Note($t) { Write-Host $t; Add-Content $report $t -Encoding utf8 }
function Check($name, [bool]$ok, $extra = '') {
    if (-not $ok) { $script:failed++ }
    Note ("{0}  {1} {2}" -f $(if ($ok) { 'PASS' } else { 'FAIL' }), $name, $extra)
}
function Wait-For([scriptblock]$test, $ms = 4000) {
    $w = [Diagnostics.Stopwatch]::StartNew()
    while ($w.ElapsedMilliseconds -lt $ms) { if (& $test) { return $true }; Start-Sleep -Milliseconds 15 }
    return $false
}
function Shot($name) {
    $s = [Windows.Forms.SystemInformation]::VirtualScreen
    if (-not $env:GITHUB_ACTIONS) {
        $h = 'Open a link in Niwcast', 'Niwcast Settings', 'Welcome to Niwcast', 'Niwcast', 'Niwcast message' | ForEach-Object { Named $_ } | Where-Object { $_ -ne [IntPtr]::Zero } | Select-Object -First 1
        if (-not $h) { Note "      no window to picture for $name"; return }
        $r = [Win]::Frame($h); $s = New-Object Drawing.Rectangle $r.L, $r.T, ($r.R - $r.L), ($r.B - $r.T)
    }
    $b = New-Object Drawing.Bitmap $s.Width, $s.Height
    $g = [Drawing.Graphics]::FromImage($b); $g.CopyFromScreen($s.Left, $s.Top, 0, 0, $b.Size); $g.Dispose()
    $b.Save((Join-Path $out "$name.png"), [Drawing.Imaging.ImageFormat]::Png); $b.Dispose()
}
# Apart from Niwcast's own shortcuts, keys go only to its windows.
function Press {
    if ("$args" -notin 'Alt Shift Space', 'Alt Space', 'Ctrl Alt F9') { [Win]::OursInFront() }
    [Win]::Chord([uint16[]]@($args | ForEach-Object { $VK[$_] })); Start-Sleep -Milliseconds 120
}
function Close-Panel { if (Shows 'Niwcast') { Press Esc; [void](Wait-For { -not (Shows 'Niwcast') }) } }
function Named($title) { [Win]::Named([uint32]$script:proc.Id, $title) }
function Shows($title) { (Named $title) -ne [IntPtr]::Zero }
function Click($x, $y) { [Win]::Move($x, $y); Start-Sleep -Milliseconds 150; [Win]::Button($true); Start-Sleep -Milliseconds 40; [Win]::Button($false); Start-Sleep -Milliseconds 500 }
function Size($r) { "$($r.R - $r.L)x$($r.B - $r.T) at $($r.L),$($r.T)" }
function Start-App($settings, $local = '{"onboarded":true}') {
    if ($script:proc) { $script:proc | Stop-Process -Force -ErrorAction SilentlyContinue; Start-Sleep -Milliseconds 700 }
    Remove-Item "$data\settings.json" -ErrorAction SilentlyContinue
    if ($settings) { [IO.File]::WriteAllText("$data\settings.json", $settings) }
    [IO.File]::WriteAllText("$data\features\settings\local.json", $local)
    $script:proc = Start-Process $exe -PassThru; [Win]::Tested = $script:proc.Id
    Start-Sleep -Seconds 4
}
function Finish {
    $script:proc | Stop-Process -Force -ErrorAction SilentlyContinue
    Get-ChildItem "$data\logs" -ErrorAction SilentlyContinue | ForEach-Object { Get-Content $_.FullName -Tail 200 | Set-Content (Join-Path $out 'app-log.txt') -Encoding utf8 }
    Note "`n$($script:failed) failed"
    exit $script:failed
}
trap { $script:failed++; Note "STOP  $_"; Finish }
function Open-Link($address) { Start-Process $exe -ArgumentList $address; Start-Sleep -Milliseconds 300 }
# Each part goes on when an earlier one breaks, so one run tells as much as it can.
function Part($name, [scriptblock]$do) {
    Note "`n$name"
    try { & $do } catch {
        if ("$_" -match 'SOMEONE') { Note 'STOP  Someone started to use the PC, so the test ended.'; $script:failed++; Finish }
        Check $name $false "$_ line $($_.InvocationInfo.ScriptLineNumber)"; Shot "broke-$($name -replace '\W+', '-')"
    }
}

Start-Watched 240 $exe $others
$env:NIWCAST_DATA = $data

# Which shortcut this run may press. Alt+Space may belong to another program on this PC, which must not notice the test.
$hold = {
    param($mods, $key)
    $p = Start-Process powershell -PassThru -WindowStyle Hidden -ArgumentList '-NoProfile', '-EncodedCommand', ([Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes(@"
Add-Type -Name K -Namespace H -MemberDefinition '[DllImport("user32.dll")] public static extern bool RegisterHotKey(IntPtr h, int id, uint m, uint k);'
if (-not [H.K]::RegisterHotKey([IntPtr]::Zero, 1, $mods, $key)) { exit 3 }
Start-Sleep 40
"@)))
    Add-Content $others $p.Id; Start-Sleep -Seconds 4; $p
}
$script:keys = 'Alt', 'Shift', 'Space'

Part 'The shortcut is taken' {
    $holder = & $hold 1 0x20
    $free = -not $holder.HasExited
    Note "      Alt+Space was $(if ($free) { 'free, so this test held it' } else { 'held by another program' })"
    if (-not $free) {
        Start-App $null
        Shot '1-taken-message'
        Press Alt Shift Space
        Check 'Alt+Shift+Space opens the panel while another program holds Alt+Space' (Wait-For { Shows 'Niwcast' })
        Start-Sleep -Milliseconds 400; Close-Panel
        # The way back is tried with a shortcut that nobody uses.
        $holder = & $hold 3 0x78
        $want = 'Ctrl', 'Alt', 'F9'; $settings = '{"hotkey":"Ctrl+Alt+F9","defaults":2}'
        if ($holder.HasExited) { throw 'Ctrl+Alt+F9 is taken too.' }
    } else { $want = 'Alt', 'Space'; $settings = $null }
    Start-App $settings
    Shot '1-held-message'
    Press Alt Shift Space
    Check 'Alt+Shift+Space opens the panel meanwhile' (Wait-For { Shows 'Niwcast' })
    Start-Sleep -Milliseconds 500; Shot '1-held-panel'; Close-Panel
    Open-Link 'niwcast://settings/general'; [void](Wait-For { Shows 'Niwcast Settings' }); Start-Sleep 2; Shot '1-held-settings'
    Press Alt F4
    Check 'Alt+F4 closes Settings' (Wait-For { -not (Shows 'Niwcast Settings') })
    $holder | Stop-Process -Force
    Start-Sleep -Seconds 7
    Press @want
    Check "$want opens the panel once it is free" (Wait-For { Shows 'Niwcast' })
    Start-Sleep -Milliseconds 400; Close-Panel
    Press Alt Shift Space; Start-Sleep -Milliseconds 700
    Check 'Alt+Shift+Space is let go' (-not (Shows 'Niwcast'))
    $script:keys = $want; $script:settings = $settings
}

Part 'Quick reopening' {
    foreach ($gap in 20, 60, 150, 400) {
        Press @script:keys; $first = Wait-For { Shows 'Niwcast' }; Start-Sleep -Milliseconds 400
        Press @script:keys; $shut = Wait-For { -not (Shows 'Niwcast') }; Start-Sleep -Milliseconds $gap
        Press @script:keys; [void](Wait-For { Shows 'Niwcast' }); Start-Sleep -Milliseconds 1200
        Check "it stays open when reopened $gap ms after closing" ($first -and $shut -and (Shows 'Niwcast'))
        Close-Panel
        Start-Sleep -Milliseconds 400
    }
}

# From here on, no shortcut is needed.
Part 'The old default moves' {
    Start-App '{"hotkey":"Alt+Shift+Space"}'
    $now = Get-Content "$data\settings.json" -Raw | ConvertFrom-Json
    Check 'the old default hotkey becomes Alt+Space' ($now.hotkey -eq 'Alt+Space' -and $now.defaults -eq 2) $now.hotkey
}

Part 'Title bar' {
    foreach ($look in 'light', 'dark') {
        Start-App "{`"appearance`":`"$look`",`"defaults`":2}"
        Open-Link 'niwcast://settings/general'
        Check "Settings opens, $look" (Wait-For { Shows 'Niwcast Settings' } 8000); Start-Sleep 2; Shot "2-settings-$look"
    }
    $h = Named 'Niwcast Settings'
    $frame = { [Win]::Frame($h) }
    $r = & $frame; Note "      starts $(Size $r)"
    [Win]::Drag($r.L + 420, $r.T + 14, $r.L + 460, $r.T + 44)
    $n = & $frame; Check 'dragging the bar moves the window' ($n.L -eq $r.L + 40 -and $n.T -eq $r.T + 30) (Size $n)
    $twice = { $r = & $frame; [Win]::Move($r.L + 420, $r.T + 14); Start-Sleep -Milliseconds 700; 1..2 | ForEach-Object { [Win]::Button($true); [Win]::Button($false); Start-Sleep -Milliseconds 60 }; Start-Sleep -Milliseconds 700 }
    & $twice; $area = [Windows.Forms.Screen]::PrimaryScreen.WorkingArea; $r = & $frame
    Check 'a double click on the bar maximises' ([Win]::IsZoomed($h)) (Size $r)
    Check 'it fills the screen beside the taskbar' ([Math]::Abs($r.R - $area.Right) -le 1 -and [Math]::Abs($r.B - $area.Bottom) -le 1 -and $r.T -ge -1) "work area $($area.Width)x$($area.Height)"
    Shot '2-maximised'
    & $twice; Check 'a double click restores' (-not [Win]::IsZoomed($h))
    foreach ($round in 1, 2) {
        $r = & $frame; [Win]::Move($r.R - 66, $r.T + 18); Start-Sleep -Milliseconds 1500; Shot "2-snap-layouts-$round"
        Click ($r.R - 66) ($r.T + 18); Check "the maximise button works, round $round" ([Win]::IsZoomed($h)); Shot "2-max-button-$round"
        $r = & $frame; Click ($r.R - 66) ($r.T + 18); Check "the restore button works, round $round" (-not [Win]::IsZoomed($h))
        if ($round -eq 1) {
            # Windows' own resize edges lie just outside what is drawn.
            $r = & $frame; [Win]::Drag($r.R + 3, $r.T + 300, $r.R - 97, $r.T + 300)
            $n = & $frame; Check 'dragging the right edge resizes' ([Math]::Abs(($r.R - $n.R) - 100) -le 4) (Size $n)
            $r = & $frame; [Win]::Drag($r.L + 300, $r.B + 3, $r.L + 300, $r.B - 57)
            $n = & $frame; Check 'dragging the bottom edge resizes' ([Math]::Abs(($r.B - $n.B) - 60) -le 4) (Size $n)
        }
    }
    [Win]::Move(5, 5); Start-Sleep -Milliseconds 500; Shot '2-after-hover'
    Press Win Left; Start-Sleep 1; $r = & $frame; Shot '2-snapped'
    Check 'Win+Left snaps it to half the screen' ([Math]::Abs(($r.R - $r.L) - $area.Width / 2) -le 60 -and $r.L -le 2) (Size $r)
    # The snap suggestions beside it would take the mouse. They go when the window gets the focus back.
    [void][Win]::SetForegroundWindow($h); Start-Sleep 1
    $r = & $frame; [Win]::Drag($r.R + 3, $r.T + 300, $r.R + 63, $r.T + 300); $n = & $frame
    Check 'a snapped window resizes by its edge' ([Math]::Abs(($n.R - $r.R) - 60) -le 4) (Size $n)
    [Win]::Drag($n.L + 420, $n.T + 14, $n.L + 520, $n.T + 114); $n = & $frame; Shot '2-pulled-out'
    Check 'dragging the bar pulls it out again' ($n.T -gt 60) (Size $n)
    $r = & $frame; Click ($r.R - 110) ($r.T + 18); Check 'the minimise button works' ([Win]::IsIconic($h))
    [void][Win]::ShowWindow($h, 9); [void][Win]::SetForegroundWindow($h); Start-Sleep 1
    $r = & $frame; [Win]::Move($r.R - 22, $r.T + 18); Start-Sleep -Milliseconds 400; Shot '2-close-hover'
    Click ($r.R - 22) ($r.T + 18); Check 'the close button works' (Wait-For { -not (Shows 'Niwcast Settings') })
}

Part 'Link question' {
    $title = 'Open a link in Niwcast'
    Open-Link 'niwcast://command/niwcast/emoji'
    Check 'the question opens' (Wait-For { Shows $title } 8000); Start-Sleep 1; Shot '3-question'
    $r = [Win]::Frame((Named $title)); Note "      $(Size $r)"
    Press Esc; Check 'Esc closes it' (Wait-For { -not (Shows $title) }); Check 'and runs nothing' (-not (Shows 'Niwcast'))
    Open-Link 'niwcast://command/niwcast/emoji'; [void](Wait-For { Shows $title } 8000); Start-Sleep 1
    # Inside the see-through edge of its window, so that a click never reaches what is behind.
    Click ($r.L + 8) ($r.T + 100); Check 'a click beside it closes it' (Wait-For { -not (Shows $title) })
}

Part 'Welcome guide' {
    Start-App $null '{}'
    Check 'the guide opens on first start' (Wait-For { Shows 'Welcome to Niwcast' } 8000); Start-Sleep 2; Shot '4-welcome'
}

Finish
