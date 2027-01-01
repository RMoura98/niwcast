# Writes the winget files for a published release, checks them, and installs and removes Niwcast with them. Only on a cloud machine.
#   scripts\winget.ps1 -Tag v0.2.0 -To winget
param([Parameter(Mandatory)][string]$Tag, [Parameter(Mandatory)][string]$To)
$ErrorActionPreference = 'Stop'
if (-not $env:CI) { throw 'This installs and removes Niwcast, so it only runs on a cloud machine.' }
if ($Tag -notmatch '^v\d+\.\d+\.\d+$') { throw "$Tag is not a release such as v0.2.0" }
$version = $Tag.Substring(1)
$release = Invoke-RestMethod "https://api.github.com/repos/RMoura98/niwcast/releases/tags/$Tag" -Headers @{ Authorization = "Bearer $env:GH_TOKEN" }

# From the public link, as winget downloads it.
$setup = Join-Path ([IO.Path]::GetTempPath()) 'niwcast-setup.exe'
Invoke-WebRequest "https://github.com/RMoura98/niwcast/releases/download/$Tag/Niwcast_${version}_x64-setup.exe" -OutFile $setup
$values = @{ version = $version; sha256 = (Get-FileHash $setup).Hash; date = ([DateTime]$release.published_at).ToUniversalTime().ToString('yyyy-MM-dd') }

New-Item -ItemType Directory -Force $To | Out-Null
foreach ($file in Get-ChildItem (Join-Path $PSScriptRoot '..\packaging\winget\*.yaml')) {
    $text = [IO.File]::ReadAllText($file.FullName) -replace "`r`n", "`n"
    foreach ($name in $values.Keys) { $text = $text.Replace("{$name}", $values[$name]) }
    if ($text -match '\{\w+\}') { throw "$($file.Name) still has $($Matches[0])" }
    [IO.File]::WriteAllText((Join-Path (Resolve-Path $To) $file.Name), $text)
}

# Stops after two minutes, for example when a setup window waits for a click, and shows what was running.
function Winget-Run {
    Write-Host "winget $args"
    $p = Start-Process winget $args -NoNewWindow -PassThru; $null = $p.Handle
    if (-not $p.WaitForExit(120000)) {
        Get-CimInstance Win32_Process | Where-Object { $_.CommandLine -match 'niwcast' } | ForEach-Object { Write-Host "RUNNING  $($_.Name)  $($_.CommandLine)" }
        Get-Process | Where-Object MainWindowTitle | ForEach-Object { Write-Host "WINDOW  $($_.Name)  $($_.MainWindowTitle)" }
        Get-ChildItem "$env:LOCALAPPDATA\Packages\Microsoft.DesktopAppInstaller_8wekyb3d8bbwe\LocalState\DiagOutputDir\*.log" |
            Sort-Object LastWriteTime | Select-Object -Last 1 | Get-Content -Tail 30 | Out-Host
        $p.Kill(); throw "winget $($args[0]) took more than two minutes"
    }
    if ($p.ExitCode) { throw "winget $($args[0]) failed ($($p.ExitCode))" }
}
Winget-Run --version
$said = @(winget validate --manifest $To --disable-interactivity); $code = $LASTEXITCODE; $said | Out-Host
# The winget on GitHub's machines can be older than the files' schema, and then only warns about the address in their first line.
$others = @($said -match 'Manifest (Warning|Error)' -notmatch 'The schema header URL does not match')
$onlyWarnings = -1978335192
if ($others -or $code -notin 0, $onlyWarnings) { throw "winget validate failed ($code)" }
# Files from a folder count as from the internet, so Windows asks before it opens an unsigned setup, and nobody is here to answer.
$env:SEE_MASK_NOZONECHECKS = 1
Winget-Run settings --enable LocalManifestFiles
Winget-Run install --manifest $To --accept-package-agreements --accept-source-agreements --silent --disable-interactivity
$installed = (Get-ItemProperty HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Niwcast).DisplayVersion
if ($installed -ne $version) { throw "winget installed $installed" }
if (-not (Test-Path "$env:LOCALAPPDATA\Niwcast\niwcast.exe")) { throw 'niwcast.exe is missing' }
Winget-Run uninstall --manifest $To --accept-source-agreements --silent --disable-interactivity
Write-Host "PASS  winget checks, installs and removes Niwcast $version"
exit 0 # Not the code of the last winget call, which can be the warning above.
