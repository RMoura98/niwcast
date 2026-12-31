# Made-up content for a test copy of Niwcast. The script that loads it sets $root and $data first and has loaded page.ps1.
function Utf8($path, $text) { [IO.File]::WriteAllText($path, $text) }
New-Item -ItemType Directory -Force "$data/features/settings", "$data/made/files/proof-folder", "$data/made/programs" | Out-Null

# Made-up things to find.
$made = (Resolve-Path "$data/made").Path
Utf8 "$made/files/proof-of-search.txt" 'Words inside the proof file'
if ($env:SystemRoot) { Copy-Item "$env:SystemRoot\System32\where.exe" "$made/programs/ProofProgram.exe" }

# A pretend AI model, on this PC only.
$modelPort = Free-Port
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

# It leaves the clipboard alone, and its files, notes and snippets are in its own folder.
Utf8 "$data/features/settings/local.json" '{"onboarded":true}'
Utf8 "$data/apps.txt" "ProofProgram`nCalculator`nNotepad"
$inside = { param($name) (New-Item -ItemType Directory -Force "$made/$name").FullName }
Utf8 "$data/settings.json" (@{ hotkey = $script:hotkey; defaults = 2; clipboardHistory = $false; appearance = 'dark'; trayIcon = $false; features = @{
    settings = @{ language = 'en' }
    'files-system' = @{ fileSearchScopes = "$made/files".Replace('/', [IO.Path]::DirectorySeparatorChar) }
    'notes-snippets' = @{ notesFolder = (& $inside 'notes'); snippetsFolder = (& $inside 'snippets') }
} } | ConvertTo-Json -Depth 5)
$script:things = @{ files = "$made/files"; programs = "$made/programs"; model = "http://localhost:$modelPort" } | ConvertTo-Json -Compress

# Starts the copy with WebView2's debugging port open, and returns its panel's page once it is ready.
# GitHub's machines have no sound output.
function Has-Sound { [bool]@(Get-CimInstance Win32_PnPEntity -Filter "PNPClass='AudioEndpoint'" -ErrorAction SilentlyContinue).Count }
function Start-Driven {
    $script:port = Free-Port
    $env:NIWCAST_DATA = $data
    $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=$($script:port) --remote-debugging-address=127.0.0.1"
    if ($env:GITHUB_ACTIONS) {
        # Everything there runs as administrator, and WebView2 doesn't listen to the variable then. It does to this machine's policy.
        $policy = 'HKLM:\SOFTWARE\Policies\Microsoft\Edge\WebView2\AdditionalBrowserArguments'
        New-Item $policy -Force | Out-Null
        Set-ItemProperty $policy 'niwcast.exe' $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
    }
    $script:proc = Start-Process $Exe -PassThru -ArgumentList '--at-login'
    $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = $null
    try { $page = Open-Page $script:port 'Niwcast' } catch {
        if ($env:GITHUB_ACTIONS) {
            Get-Content "$data/logs/niwcast.log" -Tail 20 -ErrorAction SilentlyContinue | ForEach-Object { Write-Host "      log $_" }
            Get-CimInstance Win32_Process -Filter "Name = 'msedgewebview2.exe'" | Select-Object -First 2 | ForEach-Object { Write-Host "      web $($_.CommandLine)" }
        }
        throw
    }
    $end = (Get-Date).AddSeconds(20)
    while (-not (Js $page "typeof info === 'object' && !!info && pages.size > 5") -and (Get-Date) -lt $end) { Start-Sleep -Milliseconds 300 }
    [void](Js $page "globalThis.TEST = $($script:things); 1")
    $page
}
