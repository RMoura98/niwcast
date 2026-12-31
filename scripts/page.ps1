# Runs JavaScript in a page of a test copy of Niwcast, through WebView2's own debugging port. That port is open on this PC only, and only
# in a copy that a test started with WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS. The app itself has no such door.
function Free-Port {
    $l = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0); $l.Start(); $p = $l.LocalEndpoint.Port; $l.Stop(); $p
}
function Open-Page([int]$port, [string]$title, [int]$seconds = 20) {
    $end = (Get-Date).AddSeconds($seconds)
    while ((Get-Date) -lt $end) {
        try {
            $page = Invoke-RestMethod "http://127.0.0.1:$port/json/list" -TimeoutSec 3 | ForEach-Object { $_ } | Where-Object { $_.type -eq 'page' -and $_.title -eq $title } | Select-Object -First 1
            if ($page) {
                $socket = [Net.WebSockets.ClientWebSocket]::new()
                [void]$socket.ConnectAsync([Uri]$page.webSocketDebuggerUrl, [Threading.CancellationToken]::None).Wait(5000)
                if ($socket.State -eq 'Open') { return $socket }
            }
        } catch { }
        Start-Sleep -Milliseconds 300
    }
    throw "No page named '$title' answered."
}
$script:asked = 0
# The value of an expression, which may be a promise. Only JSON comes back.
function Js($socket, [string]$code, [int]$seconds = 60) {
    $id = ++$script:asked
    $ask = @{ id = $id; method = 'Runtime.evaluate'; params = @{ expression = $code; awaitPromise = $true; returnByValue = $true } } | ConvertTo-Json -Depth 5 -Compress
    $limit = [Threading.CancellationTokenSource]::new($seconds * 1000)
    $bytes = [Text.Encoding]::UTF8.GetBytes($ask)
    [void]$socket.SendAsync([ArraySegment[byte]]::new($bytes), 'Text', $true, $limit.Token).GetAwaiter().GetResult()
    $buffer = [byte[]]::new(65536)
    while ($true) {
        $all = [IO.MemoryStream]::new()
        do {
            $part = $socket.ReceiveAsync([ArraySegment[byte]]::new($buffer), $limit.Token).GetAwaiter().GetResult()
            if ($part.MessageType -eq 'Close') { throw 'The page closed.' }
            $all.Write($buffer, 0, $part.Count)
        } until ($part.EndOfMessage)
        $answer = [Text.Encoding]::UTF8.GetString($all.ToArray()) | ConvertFrom-Json
        if ($answer.id -ne $id) { continue }
        if ($answer.error) { throw $answer.error.message }
        if ($answer.result.exceptionDetails) { throw "$($answer.result.exceptionDetails.exception.description)$($answer.result.exceptionDetails.exception.value)" }
        return $answer.result.result.value
    }
}

# Niwcast in another language, while it runs. Its panel starts again by itself.
$script:codes = 'de', 'es', 'fr', 'pt', 'ru', 'ja', 'ko', 'zh-Hans', 'en'
function Set-Language($page, [string]$code) {
    [void](Js $page "invoke('feature_call', { area: 'settings', method: 'setLanguage', args: { language: '$code' } }), 1") # The page goes away before it could answer.
    $end = (Get-Date).AddSeconds(10)
    do {
        Start-Sleep -Milliseconds 200
        try { $now = Js $page "typeof info === 'object' && !!info && pages.size > 5 && niwcast.language.code" 5 } catch { $now = '' }
    } until ($now -eq $code -or (Get-Date) -gt $end)
    [void](Js $page ([IO.File]::ReadAllText((Join-Path $PSScriptRoot 'languages.js'))))
    $now -eq $code
}
