# Pictures each area of Niwcast on screen and tries its own windows with real keys, on made-up content. prove-quiet.ps1 checks what they do.
# It opens pages through the page itself, so few keys are needed. It never shows the list of open windows, turns on a camera or a microphone,
# reaches a real AI provider, or says yes to a question.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$exe = if ($env:NIWCAST_EXE) { $env:NIWCAST_EXE } else { Join-Path $root 'target\release\niwcast.exe' }
$out = Join-Path $root 'logs/areas'
$data = Join-Path $root 'logs/areas-data'
Remove-Item $out, $data -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $out, $data | Out-Null
$others = Join-Path $data 'others.txt'
$script:about = 'areas'
. (Join-Path $PSScriptRoot 'common.ps1')
. (Join-Path $PSScriptRoot 'page.ps1')
if ($env:NIWCAST_TEST_PAGES) { . $env:NIWCAST_TEST_PAGES } # Another way to reach the pages, where there is no WebView2.
trap { $script:failed++; Note "STOP  $_"; Finish }

Start-Watched 300 $exe $others
$script:hotkey = 'Alt+Shift+Space'
. (Join-Path $PSScriptRoot 'made.ps1')
Add-Content $others $script:model.Id
$page = Start-Driven
[Win]::Tested = $script:proc.Id
function Call($area, $method, $arguments = @{}) { Js $page "invoke('feature_call', { area: '$area', method: '$method', args: $($arguments | ConvertTo-Json -Depth 6 -Compress) }).then((r) => JSON.stringify(r))" | ConvertFrom-Json }
function Set-Field($area, $key, $value) { [void](Call 'settings' 'setField' @{ area = $area; key = $key; value = $value }) }
# The words on the page, for a check that it drew something.
function Words($socket = $page) { [string](Js $socket "document.body.textContent + ' ' + [...document.querySelectorAll('input, textarea')].map((i) => i.value).join(' ')") }
function Open-View($view, $words, $picture) {
    Open-Panel; [Win]::OursInFront()
    [void](Js $page "open('$view').then(() => 1)")
    Check "the page $view opens" (Wait-For { (Words) -match $words } 6000)
    Start-Sleep -Milliseconds 450; Shot $picture @('Niwcast')
}
function Command($id) { Open-Panel; [Win]::OursInFront(); [void](Js $page "act('open', '$id'), 1") }
function Close-Own($title) { Press Esc; Check "Esc closes $title" (Wait-For { -not (Shows $title) } 3000) }

Part 'Made-up content' {
    [void](Call 'notes-snippets' 'snippets.import' @{ snippets = @(@{ name = 'Proof Snippet'; text = 'Kind regards from the proof' }, @{ name = 'Proof Fields'; text = 'Dear {argument name="who"}, thank you.' }) })
    Set-Field 'notes-snippets' 'snippetsEnabled' $true
    [void](Call 'quicklinks' 'save' @{ name = 'Proof Link'; link = 'https://example.com/?q={argument}'; alias = 'prf'; icon = $null; openWith = $null; showsInRootSearch = $true; pinned = $false })
    [void](Call 'files-system' 'saveCommand' @{ name = 'Proof Command'; command = 'echo made-by-proof'; showsOutput = $true })
    Set-Field 'calendar-widgets' 'calendarEnabled' $true; Set-Field 'calendar-widgets' 'sampleData' $true; Set-Field 'calendar-widgets' 'showWidgets' $true
    Set-Field 'ai' 'enabled' $true; Set-Field 'ai' 'quickEnabled' $true
    [void](Call 'ai' 'saveConnection' @{ connection = @{ name = 'Pretend'; provider = 'compatible'; baseUrl = "$(($script:things | ConvertFrom-Json).model)/v1"; models = @('pretend-large') }; key = 'none' })
    Check 'it is all in place' $true
}
Part 'The first page with widgets' { Open-Panel; Start-Sleep -Milliseconds 900; Shot '1-widgets' @('Niwcast'); Press Down; Send-Key Ctrl K; Shot '1-actions' @('Niwcast'); Send-Key Esc }
Part 'Quicklinks' {
    Open-View 'quicklinks/search' 'Proof Link' '2-quicklinks'
    Send-Key Enter; Start-Sleep -Milliseconds 300; Shot '2-quicklink-field' @('Niwcast'); Send-Key Esc
    [void](Call 'quicklinks' 'create'); Open-View 'quicklinks/editor' 'Name' '2-quicklink-editor'
}
Part 'File search' {
    Open-View 'files-system/files' '' '3-files'
    Send-Text 'proof-of-search'
    Check 'typing finds a file and shows its text' (Wait-For { (Words) -match 'Words inside the proof file' } 6000); Shot '3-file-found' @('Niwcast')
    Send-Key Ctrl K; Shot '3-file-actions' @('Niwcast'); Send-Key Esc
}
Part 'System commands' {
    Open-View 'files-system/commands' 'Proof Command' '4-commands'
    Open-View 'files-system/command-editor' 'Name' '4-command-editor'
    # The question only. Esc says no.
    Command 'f:files-system/sys.restart'
    Check 'Restart asks first' (Wait-For { (Words) -match 'Restart' -and (Call 'files-system' 'question') } 4000); Start-Sleep -Milliseconds 300; Shot '4-restart-question' @('Niwcast')
    Press Esc; Check 'Esc says no' (Wait-For { -not (Call 'files-system' 'question') } 3000)
    if (@(Get-PnpDevice -Class AudioEndpoint -PresentOnly -ErrorAction SilentlyContinue).Count) {
        $level = (Call 'files-system' 'volume').percent
        [void](Call 'files-system' 'setVolume' @{ percent = $level })
        $shown = Wait-For { Shows 'Niwcast volume' } 5000
        if ($shown) { Start-Sleep -Milliseconds 200; Shot '4-volume' @('Niwcast volume') }
        Check 'the volume box shows' $shown
    } else {
        # GitHub's machines have no sound output, so the box can't be tested there.
        $said = try { Call 'files-system' 'volume' } catch { "$_" }
        Check 'it says that this machine has no sound output' ("$said" -match 'No sound output was found')
    }
}
Part 'Command output' {
    $id = ((Call 'files-system' 'commands' @{ query = '' }).rows | Where-Object { $_.name -eq 'Proof Command' }).id
    Open-Panel; [void](Call 'files-system' 'runCommand' @{ id = "$id"; values = @() })
    Check 'its window opens' (Wait-For { Shows 'Command Output' } 6000); Start-Sleep 1; Shot '5-output' @('Command Output')
    Close-Own 'Command Output'
}
Part 'Notes' {
    Command 'f:notes-snippets/notes.create'
    Check 'the note window opens' (Wait-For { Shows 'Niwcast Notes' } 6000); Start-Sleep -Milliseconds 900
    if (-not (Wait-For { [Win]::GetForegroundWindow() -eq (Named 'Niwcast Notes') } 2000)) { throw 'The note window is not in front.' }
    Send-Text 'Proof note with real keys'
    Shot '6-note' @('Niwcast Notes')
    Check 'what is typed is saved' (Wait-For { @(Call 'notes-snippets' 'notes.list' @{ query = 'real keys' }).Count -eq 1 } 6000)
    Close-Own 'Niwcast Notes'
}
Part 'Snippets' {
    Open-View 'notes-snippets/snippets' 'Proof Snippet' '7-snippets'
    [void](Call 'notes-snippets' 'snippets.edit' @{ id = $null }); Open-View 'notes-snippets/snippet-editor' '' '7-snippet-editor'
    Close-Panel; Keep-Clipboard; $typed = Join-Path $out 'pasted.txt'; Open-Target $typed
    Open-Panel; Send-Text 'proof snippet'; Press Enter
    Check 'Enter pastes a snippet into the last window' (Wait-For { (Test-Path $typed) -and [IO.File]::ReadAllText($typed).Contains('Kind regards from the proof') } 5000)
}
Part 'Snippet fields' {
    Keep-Clipboard; $typed = Join-Path $out 'pasted.txt'; Open-Target $typed
    Open-Panel; Send-Text 'proof fields'; Press Enter
    Check 'a snippet with fields asks for them' (Wait-For { Shows 'Snippet' } 6000); Start-Sleep -Milliseconds 700; Shot '7-snippet-fields' @('Snippet')
    Send-Text 'Ascend'; Press Enter
    Check 'and pastes with the answer' (Wait-For { [IO.File]::ReadAllText($typed).Contains('Dear Ascend, thank you.') } 5000)
}
if ($script:target) { $script:target | Stop-Process -Force -ErrorAction SilentlyContinue; $script:target = $null }
Part 'Calendar and widgets' {
    Open-View 'calendar-widgets/schedule' '\d' '8-schedule'
    Open-View 'calendar-widgets/create' '' '8-new-event'
    Open-View 'calendar-widgets/widgets' 'Weather' '8-manage-widgets'
}
Part 'AI' {
    Open-View 'ai/quick' '' '9-quick-ai'
    Send-Text 'Say hello'; Press Enter
    Check 'an answer streams in' (Wait-For { (Words) -match 'pretend answer' } 10000); Start-Sleep -Milliseconds 300; Shot '9-answer' @('Niwcast')
    Open-View 'ai/history' 'hello|answer' '9-history'
    Open-View 'ai/settings' 'Pretend' '9-ai-settings'
    Command 'f:ai/ai-chat'
    Check 'the chat window opens' (Wait-For { Shows 'AI Chat' } 6000); Start-Sleep 1; Shot '9-chat-window' @('AI Chat')
    Press Alt F4; Check 'Alt+F4 closes it' (Wait-For { -not (Shows 'AI Chat') } 3000)
}
Part 'Dictation' { Open-View 'dictation/models' 'Parakeet' '11-dictation' }
Part 'Settings pages' {
    [void](Call 'settings' 'showSettings' @{ tab = 'general' })
    Check 'Settings opens' (Wait-For { Shows 'Niwcast Settings' } 8000); Start-Sleep 1
    # Permissions and Sync show folders and choices of this PC, so they are left out.
    foreach ($tab in 'applications', 'commands', 'quicklinks', 'fallbacks', 'widgets', 'clipboard', 'snippets', 'file-search', 'window-management', 'navigation', 'notes', 'calendar', 'emoji', 'dictation', 'ai', 'quick-actions', 'extensions', 'about') {
        [Win]::Alone(); [void](Call 'settings' 'showSettings' @{ tab = $tab }); Start-Sleep -Milliseconds 550; Shot "12-settings-$tab" @('Niwcast Settings')
    }
    [void](Call 'settings' 'showSettings' @{ tab = 'extensions' })
    $settings = Open-Page $script:port 'Niwcast Settings'
    Check 'the Extensions page says Coming Soon' (Wait-For { (Words $settings) -match 'Coming Soon' } 3000)
    Press Alt F4; Check 'Alt+F4 closes Settings' (Wait-For { -not (Shows 'Niwcast Settings') })
}
Finish
