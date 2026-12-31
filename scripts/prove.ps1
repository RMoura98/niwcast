# Drives the built app with real key presses and saves what happened in logs\proof.
# Keys go only to Niwcast's own window, and pictures show only that. It opens Calculator and a small window to paste into, and closes both.
# It uses its own settings and history in logs\proof-data, so nothing it copies lands in the person's history.
# Text on the clipboard is put back at the end. A picture or files could not be, so then the parts that need the clipboard are left out.
param([string]$App = 'Calculator', [string]$AppProcess = 'CalculatorApp', [switch]$Browser)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$exe = if ($env:NIWCAST_EXE) { $env:NIWCAST_EXE } else { Join-Path $root 'target\release\niwcast.exe' }
$out = Join-Path $root 'logs/proof'
$data = Join-Path $root 'logs/proof-data'
Remove-Item $out, $data -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $out, "$data/features/settings" | Out-Null
$others = Join-Path $data 'others.txt'
$script:about = 'proof'
. (Join-Path $PSScriptRoot 'common.ps1')
trap { $script:failed++; Note "STOP  $_"; Finish }

Start-Watched 240 $exe $others
# Only apps every Windows PC has, so the pictures show nothing about this one.
[IO.File]::WriteAllLines("$data/apps.txt", [string[]]('Calculator', 'Camera', 'Clock', 'File Explorer', 'Microsoft Edge', 'Notepad', 'Paint', 'Photos', 'Settings', 'Snipping Tool', 'Terminal', 'Weather'))
# The welcome guide would open over the checks.
[IO.File]::WriteAllText("$data/features/settings/local.json", '{"onboarded":true}')
# Alt+Space may belong to another app on this PC.
[IO.File]::WriteAllText("$data/settings.json", '{"hotkey":"Alt+Shift+Space","defaults":2,"features":{"settings":{"language":"en"}}}')
$env:NIWCAST_DATA = $data
Start-Copy

Part 'Opening and closing' {
    Check 'starts hidden' (Is-Closed)
    $w = [Diagnostics.Stopwatch]::StartNew(); [Win]::Chord([uint16[]]($VK.Alt, $VK.Shift, $VK.Space))
    Check 'the hotkey opens the panel with the keyboard in it' (Wait-For { Is-Open }) "($($w.ElapsedMilliseconds) ms)"
    Start-Sleep -Milliseconds 500; Shot '1-open'
    Send-Text 'emo'; Shot '2-search'
    Send-Key Esc; Check 'Esc clears the text first' (Is-Open)
    Send-Key Ctrl K; Shot '3-actions'
    Send-Key Esc; Check 'Esc closes the menu first' (Is-Open)
    $r = [Win]::Frame((Named 'Niwcast')); $s = ($r.R - $r.L) / 750
    [Win]::Click($r.L + [int](30 * $s), $r.B - [int](26 * $s)); Start-Sleep -Milliseconds 400; Shot '4-menu'
    Send-Key Esc; Check 'Esc closes the app menu' (Is-Open)
    [Win]::OursInFront(); $w.Restart(); [Win]::Chord([uint16[]]@($VK.Esc))
    Check 'Esc closes the panel' (Wait-For { Is-Closed }) "($($w.ElapsedMilliseconds) ms)"
    Start-Sleep -Milliseconds 300
    Press Alt Shift Space; Check 'the hotkey opens it again' (Wait-For { Is-Open })
    Start-Sleep -Milliseconds 300
    Press Alt Shift Space; Check 'the hotkey closes it too' (Wait-For { Is-Closed })
}

Part 'Answers' {
    Open-Panel; Send-Text '12*(3+4)'; Shot '5-calculator'
    # The first currency question fetches the rates, so give it a moment.
    Send-Key Esc; Send-Text '12eur to nok'; Start-Sleep -Seconds 3; Shot '5b-currency'
    Check 'exchange rates arrived' ((App-Log) -match 'rates feed=Fiat bytes=\d+ read=true')
    Send-Key Esc; Send-Text 'bluetooth'; Shot '5c-windows-setting'
    Send-Key Esc; Send-Text '#FF7F62'; Shot '5d-color'
    Send-Key Esc; Send-Text 'g rust traits'; Shot '6-quicklink'
    if ($Browser) {
        Enter-Closes
        Check 'Enter opens the quicklink' (Wait-For { (App-Log) -match 'run kind=link action=open ok' })
        Start-Sleep -Seconds 2
    }
}

Part 'Copying an answer' {
    Keep-Clipboard
    Open-Panel; Send-Text '12*(3+4)'; Enter-Closes
    Check 'Enter copies the answer' (Wait-For { (Get-Clipboard -Raw) -eq '84' })
}

$typed = Join-Path $out 'pasted.txt'
function Pasted($text) { (Test-Path $typed) -and [IO.File]::ReadAllText($typed).Contains($text) }

Part 'Emoji' {
    Keep-Clipboard; Open-Target $typed
    Open-Panel; Send-Text 'search emoji'; Send-Key Enter; Start-Sleep -Milliseconds 400; Shot '7a-emoji-page'
    Send-Key Ctrl P; Shot '7b-emoji-categories'
    Send-Key Esc; Send-Text 'rocket'; Start-Sleep -Milliseconds 300; Shot '7-emoji'
    Enter-Closes
    Check 'Enter pastes the emoji into the last window' (Wait-For { Pasted ([char]::ConvertFromUtf32(0x1F680)) })
}

Part 'Clipboard history' {
    Keep-Clipboard; Open-Target $typed
    foreach ($copy in 'A small, fast launcher for Windows.', 'https://github.com/abue-ammar/tinycast', '#FF7F62', '#9452FF') { Copy-Text $copy; Start-Sleep -Milliseconds 500 }
    $sample = "Order $(Get-Random -Minimum 10000 -Maximum 99999) ships on Friday"
    Copy-Text $sample; Start-Sleep -Milliseconds 500
    Copy-Text 'Lunch on Thursday at 12:30?'; Start-Sleep -Milliseconds 500
    Open-Panel; Send-Text 'clipboard history'; Send-Key Enter; Start-Sleep -Milliseconds 400; Shot '8a-clipboard-page'
    Send-Key Down; Send-Key Down; Shot '8b-clipboard-color'
    Send-Key Ctrl P; Shot '8c-clipboard-types'
    Send-Key Esc; Send-Text $sample; Shot '8-clipboard'
    Enter-Closes
    Check 'an older copy pastes from clipboard history' (Wait-For { Pasted $sample })
}
if ($script:target) { $script:target | Stop-Process -Force -ErrorAction SilentlyContinue; $script:target = $null }

Part 'Launching an app' {
    $before = @(Get-Process $AppProcess -ErrorAction SilentlyContinue).Id
    Open-Panel; Send-Text $App; Shot '9-app'
    if ($before.Count) { Note "SKIP  $App was already open, so the launch can't be checked."; return }
    Enter-Closes
    Check "Enter launches $App" (Wait-For { @(Get-Process $AppProcess -ErrorAction SilentlyContinue).Count -gt 0 } 10000)
    Get-Process $AppProcess -ErrorAction SilentlyContinue | Stop-Process -ErrorAction SilentlyContinue
}

Part 'Started by hand' {
    Start-Copy @()
    Check 'it opens the panel' (Wait-For { Shows 'Niwcast' })
}

foreach ($look in @(
    @{ name = '10-light'; appearance = 'light' },
    @{ name = '12-compact'; windowMode = 'compact' })) {
    Part "Look $($look.name)" {
        $json = @{ hotkey = 'Alt+Shift+Space'; defaults = 2; features = @{ settings = @{ language = 'en' } } }
        foreach ($key in $look.Keys) { if ($key -ne 'name') { $json[$key] = $look[$key] } }
        [IO.File]::WriteAllText("$data/settings.json", ($json | ConvertTo-Json -Depth 5))
        Start-Copy
        Open-Panel
        $high = { $r = [Win]::Frame((Named 'Niwcast')); ($r.B - $r.T) / (($r.R - $r.L) / 750) }
        $compact = $look.name -eq '12-compact'
        if ($compact) { $h = & $high; Check 'compact mode opens as a slim bar' ($h -lt 90) "($([int]$h) of 475)"; Shot '12-compact' }
        Send-Text 'calc'; Shot "$($look.name)-typed"
        if ($compact) {
            $h = & $high; Check 'it grows while typing' ($h -gt 400) "($([int]$h))"
            Send-Key Esc; $h = & $high; Check 'Esc shrinks it again' ($h -lt 90) "($([int]$h))"
        }
    }
}
Finish
