# What the screen tests share. The script that loads it sets $out, $data, $exe and $others first.
$report = Join-Path $out 'report.txt'
Set-Content $report "Niwcast $script:about, $(Get-Date -Format s)" -Encoding utf8
. (Join-Path $PSScriptRoot 'keys.ps1')
$script:failed = 0; $script:passed = 0; $script:proc = $null; $script:target = $null; $script:clip = $null; $script:clipOther = $null; $script:model = $null

$hidden = @{}; if ($env:SystemRoot) { $hidden.WindowStyle = 'Hidden' }

function Note($t) { Write-Host $t; Add-Content $report $t -Encoding utf8 }
function Check($name, [bool]$ok, $extra = '') {
    if ($ok) { $script:passed++ } else { $script:failed++ }
    Note ("{0}  {1} {2}" -f $(if ($ok) { 'PASS' } else { 'FAIL' }), $name, $extra)
}
function Wait-For([scriptblock]$test, $ms = 4000) {
    $w = [Diagnostics.Stopwatch]::StartNew()
    while ($w.ElapsedMilliseconds -lt $ms) { if (& $test) { return $true }; Start-Sleep -Milliseconds 15 }
    return $false
}
function Named($title) { [Win]::Named([uint32]$script:proc.Id, $title) }
function Shows($title) { (Named $title) -ne [IntPtr]::Zero }
function Is-Open { $h = Named 'Niwcast'; $h -ne [IntPtr]::Zero -and [Win]::GetForegroundWindow() -eq $h }
function Is-Closed { -not (Shows 'Niwcast') }
function Size($r) { "$($r.R - $r.L)x$($r.B - $r.T) at $($r.L),$($r.T)" }
# Pictures show only a window of Niwcast's.
function Shot($name, [string[]]$titles = @('Open a link in Niwcast', 'Niwcast Settings', 'Welcome to Niwcast', 'Niwcast', 'Niwcast message')) {
    $h = $titles | ForEach-Object { Named $_ } | Where-Object { $_ -ne [IntPtr]::Zero } | Select-Object -First 1
    if (-not $h) { Note "      no window to picture for $name"; return }
    Save-Picture ([Win]::Frame($h)) (Join-Path $out "$name.png"); Note "      saved $name.png"
}
# Apart from Niwcast's own shortcuts, keys go only to its windows.
function Press {
    if ("$args" -notin 'Alt Shift Space', 'Alt Space', 'Ctrl Alt F9') { [Win]::OursInFront() }
    [Win]::Chord([uint16[]]@($args | ForEach-Object { $VK[$_] })); Start-Sleep -Milliseconds 120
}
function Send-Key { Press @args; Start-Sleep -Milliseconds 230 }
function Send-Text($t) { [Win]::OursInFront(); [Win]::Text($t); Start-Sleep -Milliseconds 450 }
function Close-Panel { if (Shows 'Niwcast') { Press Esc; if (-not (Wait-For { Is-Closed } 600)) { Press Esc; [void](Wait-For { Is-Closed }) } } }
function Open-Panel {
    if (Is-Open) { return }
    # As slow as a person. Reopening at once has its own check.
    Start-Sleep -Milliseconds 300
    Press Alt Shift Space
    if (-not (Wait-For { Is-Open })) { throw 'The panel did not open.' }
    Start-Sleep -Milliseconds 350
}
# Enter on a result closes the panel.
function Enter-Closes { Press Enter; if (-not (Wait-For { Is-Closed })) { throw 'Enter did not close the panel.' } }
function App-Log { $f = Join-Path $data 'logs/niwcast.log'; if (Test-Path $f) { Get-Content $f -Raw } else { '' } }
# As Windows starts it, which stays hidden. Started by hand, it opens.
function Start-Copy([string[]]$how = '--at-login') {
    if ($script:proc -and -not $script:proc.HasExited) { $script:proc | Stop-Process -Force -ErrorAction SilentlyContinue; Start-Sleep -Milliseconds 700 }
    $script:proc = if ($how) { Start-Process $exe -PassThru -ArgumentList $how } else { Start-Process $exe -PassThru }
    [Win]::Tested = $script:proc.Id
    if (-not (Wait-For { (App-Log) -match "pid=$($script:proc.Id)\b[\s\S]*ui ready" } 15000)) { throw 'Niwcast did not start.' }
    Start-Sleep -Milliseconds 800
}
function Keep-Clipboard {
    if ($null -ne $script:clip -or $script:clipOther) { return }
    $script:clip = Get-Clipboard -Raw
    if (-not $env:SystemRoot) { return }
    # Every form of what is there is kept, such as the formatting of text, to put it back at the end.
    $now = [Windows.Forms.Clipboard]::GetDataObject()
    if (-not $now -or -not @($now.GetFormats()).Count) { return }
    $copy = New-Object Windows.Forms.DataObject
    foreach ($form in $now.GetFormats($false)) { try { $part = $now.GetData($form, $false); if ($null -ne $part) { $copy.SetData($form, $false, $part) } } catch { } }
    if ($null -eq $script:clip -and -not ($copy.ContainsImage() -or $copy.ContainsFileDropList())) { throw 'The clipboard holds something that could not be put back.' }
    $script:clipOther = $copy
}
# Other programs open the clipboard for a moment after each copy, and Windows refuses a second one meanwhile.
function Copy-Text($text) {
    for ($i = 1; ; $i++) { try { Set-Clipboard -Value $text; return } catch { if ($i -ge 20) { throw }; Start-Sleep -Milliseconds 100 } }
}
function Open-Target($file) {
    if (-not $script:target -or $script:target.HasExited) {
        Remove-Item $file -ErrorAction SilentlyContinue
        $script:target = Start-Target $file
        Add-Content $others $script:target.Id
    }
    if (-not (Wait-For { Target-Active } 8000)) { throw 'The window to paste into is not in front.' }
}
# What the target window has written so far. It may be writing right now, so the file is read without keeping it from that.
function Target-Has($file, $text) {
    if (-not (Test-Path $file)) { return $false }
    try { $s = New-Object IO.StreamReader ([IO.File]::Open($file, 'Open', 'Read', 'ReadWrite')) } catch { return $false }
    try { $s.ReadToEnd().Contains($text) } finally { $s.Dispose() }
}
function Target-Active { $p = [uint32]0; [void][Win]::GetWindowThreadProcessId([Win]::GetForegroundWindow(), [ref]$p); $p -eq $script:target.Id }
function Finish {
    foreach ($p in $script:target, $script:proc, $script:model) { if ($p) { $p | Stop-Process -Force -ErrorAction SilentlyContinue } }
    # After the test copy has gone, so that it never keeps what the person had copied.
    try {
        if ($script:clipOther) { [Windows.Forms.Clipboard]::SetDataObject($script:clipOther, $true, 20, 100) } elseif ($null -ne $script:clip) { Copy-Text $script:clip }
    } catch { Note "      the clipboard could not be put back: $_"; if ($null -ne $script:clip) { try { Copy-Text $script:clip } catch { } } }
    $log = App-Log; if ($log) { ($log -split "`n" | Select-Object -Last 300) -join "`n" | Set-Content (Join-Path $out 'app-log.txt') -Encoding utf8 }
    Note "`n$($script:passed) passed, $($script:failed) failed"
    # The watching program starts the person's own copy again, if it was running.
    exit $script:failed
}
# Each part goes on when an earlier one breaks, so one run tells as much as it can.
function Part($name, [scriptblock]$do) {
    Note "`n$name"
    try { & $do } catch {
        if ("$_" -match 'SOMEONE') { Note "STOP  $_"; $script:failed++; Finish }
        Check $name $false "$_ line $($_.InvocationInfo.ScriptLineNumber)"
        try { Shot "broke-$($name -replace '\W+', '-')" } catch { Note "      no picture: $_" }
    }
    try { Close-Panel } catch { if ("$_" -match 'SOMEONE') { Note "STOP  $_"; $script:failed++; Finish } }
    if ($script:proc -and $script:proc.HasExited) { Check 'Niwcast is still running' $false; try { Start-Copy } catch { Note "STOP  $_"; Finish } }
}
