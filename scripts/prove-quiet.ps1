# Checks each area of Niwcast on its real features without showing a window, pressing a key or touching the clipboard, so the PC can be used
# meanwhile. It runs its own copy with its own data and made-up content, and never touches the person's copy.
# The screen itself, real keys and other programs are left to prove.ps1 and prove-windows.ps1.
param([string[]]$Only, [string]$Exe)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
if (-not $Exe) { $Exe = Join-Path $root 'target/release/niwcast.exe' }
$out = Join-Path $root 'logs/quiet'
$data = Join-Path $root 'logs/quiet-data'
Remove-Item $out, $data -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $out, $data | Out-Null
$report = Join-Path $out 'report.txt'
Set-Content $report "Niwcast quiet checks $(Get-Date -Format s)" -Encoding utf8
. (Join-Path $PSScriptRoot 'page.ps1')
if ($env:NIWCAST_TEST_PAGES) { . $env:NIWCAST_TEST_PAGES } # Another way to reach the pages, where there is no WebView2.
$script:failed = 0; $script:passed = 0; $script:proc = $null; $script:model = $null
function Note($t) { Write-Host $t; Add-Content $report $t -Encoding utf8 }
function Finish {
    foreach ($p in $script:proc, $script:model) { if ($p -and -not $p.HasExited) { $p | Stop-Process -Force -ErrorAction SilentlyContinue } }
    Start-Sleep -Milliseconds 700
    if (Test-Path "$data/logs/niwcast.log") { Get-Content "$data/logs/niwcast.log" -Tail 200 | Set-Content (Join-Path $out 'app-log.txt') -Encoding utf8 }
    Remove-Item $data -Recurse -Force -ErrorAction SilentlyContinue
    Note "`n$($script:passed) passed, $($script:failed) failed"
    exit $script:failed
}
trap { $script:failed++; Note "STOP  $_"; Finish }
# The person's own copy may run beside it. Two test copies may not.
if (Get-Process niwcast -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq (Resolve-Path $Exe).Path }) { Note 'A test copy of Niwcast is still running. Quit it and run this again. Nothing was started.'; exit 9 }

$script:hotkey = 'Ctrl+Alt+Shift+F11' # Nobody presses this one.
. (Join-Path $PSScriptRoot 'made.ps1')
$page = Start-Driven
# Ends the copy if this script is stopped half way.
$guard = "`$end = (Get-Date).AddMinutes(6); while ((Get-Date) -lt `$end -and (Get-Process -Id $PID -ErrorAction SilentlyContinue)) { Start-Sleep 1 }; Get-Process -Id $($script:proc.Id) -ErrorAction SilentlyContinue | Where-Object { `$_.ProcessName -eq 'niwcast' } | Stop-Process -Force"
[void](Start-Process (Get-Process -Id $PID).Path -PassThru @hidden -ArgumentList '-NoProfile', '-EncodedCommand', ([Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($guard))))
[void](Js $page "TEST.sound = $("$(Has-Sound)".ToLower()); 1")
[void](Js $page ([IO.File]::ReadAllText((Join-Path $PSScriptRoot 'quiet.js'))))
foreach ($name in (Js $page 'quiet.names.join("|")') -split '\|') {
    if ($Only -and $name -notin $Only) { continue }
    Note "`n$name"
    try { $results = Js $page "quiet.run($($name | ConvertTo-Json))" 90 | ConvertFrom-Json }
    catch { $script:failed++; Note "FAIL  $name $_"; if ($script:proc.HasExited) { throw 'Niwcast closed.' }; continue }
    foreach ($r in $results) {
        if ($r.ok) { $script:passed++ } else { $script:failed++ }
        Note ("{0}  {1} {2}" -f $(if ($r.ok) { 'PASS' } else { 'FAIL' }), $r.title, $r.note)
    }
}
function Check($title, [bool]$ok, $note = '') { if ($ok) { $script:passed++ } else { $script:failed++ }; Note ("{0}  {1} {2}" -f $(if ($ok) { 'PASS' } else { 'FAIL' }), $title, $note) }
if (-not $Only -or $Only -contains 'Languages') {
    Note "`nLanguages"
    $cut = @{}
    foreach ($code in @('en') + $script:codes) {
        Check "it changes to $code while it runs" (Set-Language $page $code)
        $left = @()
        foreach ($name in (Js $page 'words.pages()') -split '\|') {
            $seen = Js $page "words.open('$name')" | ConvertFrom-Json
            $left += $seen.english | ForEach-Object { "$name`: $_" }
            if (-not $cut.ContainsKey($name)) { $cut[$name] = @($seen.cut).Count } # English, for comparison.
            elseif (@($seen.cut).Count -gt $cut[$name]) { Note "      $name in $code may be cut off: $(@($seen.cut) -join ' | ')" }
        }
        Check "no page in $code forgot English words" ($left.Count -eq 0) (($left | Select-Object -First 12) -join '; ')
        foreach ($name in 'Create Quicklink', 'Settings', 'Search Files') {
            $found = Js $page "words.found('$name')" | ConvertFrom-Json
            Check "$name is found in $code and in English" ($found.own -and $found.own -eq $found.english -and $found.own -notmatch '^fallback') $found.said
        }
    }
}
if ($env:SystemRoot) {
    . (Join-Path $PSScriptRoot 'keys.ps1')
    if ([Win]::Panel([uint32]$script:proc.Id) -ne [IntPtr]::Zero) { $script:failed++; Note "`nFAIL  a window is showing" }
}
Finish
