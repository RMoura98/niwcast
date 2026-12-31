# Installs the setup file quietly, checks the result, installs again over it as an update does, and uninstalls.
# The person's settings and clipboard history are compared before and after, and must not change.
param([string]$Setup)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
if (-not $Setup) { $Setup = (Get-ChildItem (Join-Path $root 'installer\*-setup.exe') | Sort-Object LastWriteTime | Select-Object -Last 1).FullName }
$dir = Join-Path $env:LOCALAPPDATA 'Niwcast'
$exe = Join-Path $dir 'niwcast.exe'
$link = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\Niwcast.lnk'
$uninstall = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Niwcast'
$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$failed = 0
function Check($name, [bool]$ok, $extra = '') {
    if (-not $ok) { $script:failed++ }
    Write-Host ("{0}  {1} {2}" -f $(if ($ok) { 'PASS' } else { 'FAIL' }), $name, $extra)
}
# Only files the person made or that hold their history. The browser cache and the log change on every start.
function Fingerprint {
    $files = @(Join-Path $env:APPDATA 'app.niwcast.launcher\settings.json'; Join-Path $env:APPDATA 'app.niwcast.launcher\quicklinks.json')
    $files += @(Get-ChildItem (Join-Path $env:LOCALAPPDATA 'app.niwcast.launcher\clipboard') -File -Recurse -ErrorAction SilentlyContinue).FullName
    ($files | Where-Object { $_ -and (Test-Path $_) } | ForEach-Object { "$_ $((Get-FileHash $_).Hash)" }) -join "`n"
}
if (Test-Path $exe) { Write-Host 'STOP  Niwcast is already installed. Nothing was changed.'; exit 1 }
if (Get-Process niwcast -ErrorAction SilentlyContinue) { Write-Host 'STOP  Close Niwcast first. Nothing was changed.'; exit 1 }

$before = Fingerprint
$w = [Diagnostics.Stopwatch]::StartNew()
$p = Start-Process $Setup '/S' -Wait -PassThru
Check 'installs without asking for admin rights' ($p.ExitCode -eq 0 -and (Test-Path $exe)) ("({0:N1} s, setup file {1:N1} MB)" -f $w.Elapsed.TotalSeconds, ((Get-Item $Setup).Length / 1MB))
Check 'is in the Start menu' (Test-Path $link)
Check 'is in the list of installed apps' (Test-Path $uninstall) "version $((Get-ItemProperty $uninstall -ErrorAction SilentlyContinue).DisplayVersion)"

# From here the installed app runs with test data, so the person's files stay as they are.
$env:NIWCAST_DATA = Join-Path $root 'logs\installer-data'
New-Item -ItemType Directory -Force $env:NIWCAST_DATA | Out-Null
$app = Start-Process $exe '--at-login' -PassThru; Start-Sleep -Seconds 4
Check 'the installed app starts' (-not $app.HasExited)
$env:NIWCAST_DATA = $null
Check 'does not start with Windows until asked' (-not (Get-ItemProperty $run -ErrorAction SilentlyContinue).Niwcast)

$p = Start-Process $Setup '/S' -Wait -PassThru
Check 'installs over itself while running' ($p.ExitCode -eq 0 -and (Test-Path $exe))
Check 'settings and clipboard history are unchanged' ((Fingerprint) -eq $before)

# The way "Install and Restart" in Settings runs it. The new copy opens with the person's own data, so only on a cloud machine.
if ($env:CI) {
    $old = @(Get-Process niwcast -ErrorAction SilentlyContinue).Id
    if (-not $old) { $old = @((Start-Process $exe '--at-login' -PassThru).Id); Start-Sleep -Seconds 4 }
    Start-Process $Setup '/P', '/R', '/UPDATE'
    $w.Restart(); $new = $null
    while (-not $new -and $w.Elapsed.TotalSeconds -lt 90) { Start-Sleep -Milliseconds 500; $new = Get-Process niwcast -ErrorAction SilentlyContinue | Where-Object { $_.Id -notin $old -and $_.Path -eq $exe } }
    Check 'an update closes the app, installs and opens it again' ([bool]$new -and -not (Get-Process -Id $old -ErrorAction SilentlyContinue)) ("({0:N0} s)" -f $w.Elapsed.TotalSeconds)
    Start-Sleep -Seconds 3
}
Get-Process niwcast -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe } | Stop-Process -Force
# The updated copy just made its first settings here. Uninstalling must keep those.
if ($env:CI) { Start-Sleep -Seconds 1; $before = Fingerprint; Check 'the updated app saved its settings' ([bool]$before) }
# As "Launch at login" in Settings does, to see that uninstalling removes it.
New-ItemProperty $run -Name Niwcast -Value "`"$exe`"" -Force | Out-Null
Start-Process (Join-Path $dir 'uninstall.exe') '/S' -Wait
$w.Restart(); while ((Test-Path $exe) -and $w.ElapsedMilliseconds -lt 20000) { Start-Sleep -Milliseconds 200 }
Start-Sleep -Seconds 1
Check 'uninstall removes the app' (-not (Test-Path $dir))
Check 'uninstall removes the Start menu entry' (-not (Test-Path $link))
Check 'uninstall removes it from installed apps' (-not (Test-Path $uninstall))
Check 'uninstall removes the start with Windows entry' (-not (Get-ItemProperty $run -ErrorAction SilentlyContinue).Niwcast)
Check 'settings and clipboard history are still there' ((Fingerprint) -eq $before)
Write-Host "$failed failed"
exit $failed
