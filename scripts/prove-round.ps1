# One round of every screen test, one after the other. A test that fails or breaks never stops the next. A person at the PC ends the one
# that runs, and the next waits until the PC has been left alone for a minute again.
$folder = Join-Path (Split-Path $PSScriptRoot) 'logs/round'
New-Item -ItemType Directory -Force $folder | Out-Null
$start = Get-Date; $all = @()
$env:NIWCAST_ROUND = ''
foreach ($test in 'prove', 'prove-windows', 'prove-areas', 'prove-languages', 'prove-opening') {
    $log = Join-Path $folder "$test.txt"
    & (Get-Process -Id $PID).Path -NoProfile -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot "$test.ps1") *>&1 | Tee-Object $log | Write-Host
    $text = @(Get-Content $log)
    $all += "{0}: {1}" -f $test, $(if ($text -match '^\d+ passed') { @($text -match '^\d+ passed')[-1] } else { 'did not finish' })
    $env:NIWCAST_ROUND = if ($text -match 'SOMEONE') { '' } else { '1' }
    Start-Sleep 4 # The watching program closes what the test left.
}
$all += "It took {0:N1} minutes." -f ((Get-Date) - $start).TotalMinutes
$env:NIWCAST_ROUND = ''
$all | Tee-Object (Join-Path $folder 'summary.txt')
