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
New-Item -ItemType Directory -Force $out, "$data/features/settings", "$data/made/files/proof-folder", "$data/made/programs" | Out-Null
$report = Join-Path $out 'report.txt'
Set-Content $report "Niwcast quiet checks $(Get-Date -Format s)" -Encoding utf8
. (Join-Path $PSScriptRoot 'page.ps1')
if ($env:NIWCAST_TEST_PAGES) { . $env:NIWCAST_TEST_PAGES } # Another way to reach the pages, where there is no WebView2.
$script:failed = 0; $script:passed = 0; $script:proc = $null; $script:model = $null
function Note($t) { Write-Host $t; Add-Content $report $t -Encoding utf8 }
function Utf8($path, $text) { [IO.File]::WriteAllText($path, $text) }
function Finish {
    foreach ($p in $script:proc, $script:model) { if ($p -and -not $p.HasExited) { $p | Stop-Process -Force -ErrorAction SilentlyContinue } }
    Start-Sleep -Milliseconds 700
    if (Test-Path "$data/logs/niwcast.log") { Get-Content "$data/logs/niwcast.log" -Tail 200 | Set-Content (Join-Path $out 'app-log.txt') -Encoding utf8 }
    Remove-Item $data -Recurse -Force -ErrorAction SilentlyContinue
    Note "`n$($script:passed) passed, $($script:failed) failed"
    exit $script:failed
}
trap { $script:failed++; Note "STOP  $_"; Finish }
if (Get-Process niwcast -ErrorAction SilentlyContinue) { Note 'Niwcast is already running on this PC. Quit it and run this again. Nothing was started.'; exit 9 }

# Made-up things to find.
$made = (Resolve-Path "$data/made").Path
Utf8 "$made/files/proof-of-search.txt" 'Words inside the proof file'
if ($env:SystemRoot) { Copy-Item "$env:SystemRoot\System32\where.exe" "$made/programs/ProofProgram.exe" }
Copy-Item (Join-Path $root 'crates/extensions/tests/probe') "$made/probe" -Recurse

# A pretend AI model, on this PC only.
$modelPort = Free-Port; $port = Free-Port
$code = @"
`$l = [Net.HttpListener]::new(); `$l.Prefixes.Add('http://localhost:$modelPort/'); `$l.Start()
`$end = (Get-Date).AddMinutes(6)
while ((Get-Date) -lt `$end -and (Get-Process -Id $PID -ErrorAction SilentlyContinue)) {
    `$wait = `$l.GetContextAsync()
    while (-not `$wait.Wait(500)) { if (-not (Get-Process -Id $PID -ErrorAction SilentlyContinue)) { exit } }
    `$c = `$wait.Result
    if (`$c.Request.HttpMethod -eq 'GET') { `$c.Response.ContentType = 'application/json'; `$t = '{"data":[{"id":"pretend-large"}]}' }
    else {
        `$c.Response.ContentType = 'text/event-stream'
        `$t = 'data: {"choices":[{"delta":{"content":"This is a "}}]}' + "``n``n" + 'data: {"choices":[{"delta":{"content":"pretend answer."}}]}' + "``n``n" + 'data: {"choices":[{"delta":{},"finish_reason":"stop"}]}' + "``n``ndata: [DONE]``n``n"
    }
    `$b = [Text.Encoding]::UTF8.GetBytes(`$t); `$c.Response.OutputStream.Write(`$b, 0, `$b.Length); `$c.Response.Close()
}
"@
$hidden = @{}; if ($env:SystemRoot) { $hidden.WindowStyle = 'Hidden' }
$script:model = Start-Process (Get-Process -Id $PID).Path -PassThru @hidden -ArgumentList '-NoProfile', '-EncodedCommand', ([Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($code)))

# Its shortcut is one nobody presses, it leaves the clipboard alone, and its files, notes and snippets are in its own folder.
Utf8 "$data/features/settings/local.json" '{"onboarded":true}'
Utf8 "$data/apps.txt" "ProofProgram`nCalculator`nNotepad"
$inside = { param($name) (New-Item -ItemType Directory -Force "$made/$name").FullName }
Utf8 "$data/settings.json" (@{ hotkey = 'Ctrl+Alt+Shift+F11'; defaults = 2; clipboardHistory = $false; appearance = 'dark'; trayIcon = $false; features = @{
    'files-system' = @{ fileSearchScopes = "$made/files".Replace('/', [IO.Path]::DirectorySeparatorChar) }
    'notes-snippets' = @{ notesFolder = (& $inside 'notes'); snippetsFolder = (& $inside 'snippets') }
} } | ConvertTo-Json -Depth 5)

$env:NIWCAST_DATA = $data
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=$port --remote-debugging-address=127.0.0.1"
$script:proc = Start-Process $Exe -PassThru
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = $null
# Ends the copy if this script is stopped half way.
$guard = "`$end = (Get-Date).AddMinutes(6); while ((Get-Date) -lt `$end -and (Get-Process -Id $PID -ErrorAction SilentlyContinue)) { Start-Sleep 1 }; Get-Process -Id $($script:proc.Id) -ErrorAction SilentlyContinue | Where-Object { `$_.ProcessName -eq 'niwcast' } | Stop-Process -Force"
[void](Start-Process (Get-Process -Id $PID).Path -PassThru @hidden -ArgumentList '-NoProfile', '-EncodedCommand', ([Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($guard))))
$page = Open-Page $port 'Niwcast'
$end = (Get-Date).AddSeconds(20)
while (-not (Js $page "typeof info === 'object' && !!info && pages.size > 5") -and (Get-Date) -lt $end) { Start-Sleep -Milliseconds 300 }
$test = @{ files = "$made/files"; programs = "$made/programs"; extension = "$made/probe"; model = "http://localhost:$modelPort" } | ConvertTo-Json -Compress
[void](Js $page "globalThis.TEST = $test; 1")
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
$seen = Js $page "document.hidden"
Note "`nThe panel stayed hidden: $seen"
Finish
