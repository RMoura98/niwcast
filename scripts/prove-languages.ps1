# Pictures Niwcast in each of its languages and changes the language while its windows are open, on made-up content.
# prove-quiet.ps1 looks through every page for forgotten English. This one is for the letters, the space they take, and the Settings window.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$exe = if ($env:NIWCAST_EXE) { $env:NIWCAST_EXE } else { Join-Path $root 'target\release\niwcast.exe' }
$out = Join-Path $root 'logs/languages'
$data = Join-Path $root 'logs/languages-data'
Remove-Item $out, $data -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $out, $data | Out-Null
$others = Join-Path $data 'others.txt'
$script:about = 'languages'
. (Join-Path $PSScriptRoot 'common.ps1')
. (Join-Path $PSScriptRoot 'page.ps1')
if ($env:NIWCAST_TEST_PAGES) { . $env:NIWCAST_TEST_PAGES } # Another way to reach the pages, where there is no WebView2.
trap { $script:failed++; Note "STOP  $_"; Finish }

Start-Watched 280 $exe $others
$script:hotkey = 'Alt+Shift+Space'
. (Join-Path $PSScriptRoot 'made.ps1')
Add-Content $others $script:model.Id
$page = Start-Driven
[Win]::Tested = $script:proc.Id
function Call($area, $method, $arguments = @{}) { Js $page "invoke('feature_call', { area: '$area', method: '$method', args: $($arguments | ConvertTo-Json -Depth 6 -Compress) }).then((r) => JSON.stringify(r))" | ConvertFrom-Json }
function Picture-View($view, $picture) { Open-Panel; [Win]::OursInFront(); [void](Js $page "open('$view').then(() => 1)"); Start-Sleep -Milliseconds 350; Shot $picture @('Niwcast') }
$looker = [IO.File]::ReadAllText((Join-Path $PSScriptRoot 'languages.js'))
# Permissions and Sync show folders and choices of this PC, so they are left out.
$tabs = 'general', 'applications', 'commands', 'quicklinks', 'fallbacks', 'widgets', 'clipboard', 'snippets', 'file-search', 'window-management', 'navigation', 'notes', 'calendar', 'emoji', 'dictation', 'ai', 'quick-actions', 'extensions', 'about'

Part 'Made-up content' {
    [void](Call 'settings' 'setField' @{ area = 'general'; key = 'clipboardHistory'; value = $true })
    Keep-Clipboard
    foreach ($copy in 'https://example.com/a-page', '#FF7F62', 'Lunch on Thursday at 12:30?') { Copy-Text $copy; Start-Sleep -Milliseconds 500 }
    [void](Call 'quicklinks' 'save' @{ name = 'Proof Link'; link = 'https://example.com/?q={argument}'; alias = 'prf'; icon = $null; openWith = $null; showsInRootSearch = $true; pinned = $false })
    [void](Call 'files-system' 'saveCommand' @{ name = 'Proof Command'; command = 'echo made-by-proof'; showsOutput = $true })
    Check 'it is all in place' $true
}
foreach ($code in $script:codes | Where-Object { $_ -ne 'en' }) {
    Part "The panel in $code" {
        Check "it changes to $code while it runs" (Set-Language $page $code)
        Open-Panel; Shot "$code-1-first" @('Niwcast'); Press Down; Send-Key Ctrl K; Shot "$code-2-actions" @('Niwcast'); Send-Key Esc
        Picture-View 'clipboard' "$code-3-clipboard"
        Picture-View 'files-system/files' "$code-4-files"
        Picture-View 'files-system/command-editor' "$code-5-command-editor"
        Picture-View 'calendar-widgets/create' "$code-5-new-event"
        Close-Panel
    }
}
Part 'Settings' {
    [void](Call 'settings' 'showSettings' @{ tab = 'general' })
    Check 'it opens' (Wait-For { [Win]::GetForegroundWindow() -eq [Win]::Panel([uint32]$script:proc.Id) } 8000); Start-Sleep 1
    $settings = Open-Page $script:port (Js $page "tr('Niwcast Settings')")
    [void](Js $settings $looker)
    foreach ($code in @('en') + @($script:codes | Where-Object { $_ -ne 'en' })) {
        [Win]::Alone()
        [void](Set-Language $page $code)
        Check "the open window changes to $code" (Wait-For { (Js $settings 'niwcast.language.code') -eq $code } 5000)
        $left = @(); $cut = @()
        foreach ($tab in $tabs) {
            [Win]::Alone(); [void](Call 'settings' 'showSettings' @{ tab = $tab }); Start-Sleep -Milliseconds 220
            $seen = Js $settings "words.look('$tab')" | ConvertFrom-Json
            $left += $seen.english | ForEach-Object { "$tab`: $_" }; $cut += $seen.cut | ForEach-Object { "$tab`: $_" }
            if ($tab -in 'general', 'clipboard') { [Win]::OursInFront(); Save-Picture ([Win]::Frame([Win]::GetForegroundWindow())) (Join-Path $out "$code-6-settings-$tab.png") }
        }
        Check "no settings page in $code forgot English words" ($left.Count -eq 0) (($left | Select-Object -First 12) -join '; ')
        if ($cut) { Note "      may be cut off: $(($cut | Select-Object -First 12) -join ' | ')" }
    }
}
Finish
