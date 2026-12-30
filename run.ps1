# Builds Niwcast, starts it, and saves everything to logs\. Run it from any folder:
#   powershell -ExecutionPolicy Bypass -File run.ps1
# -Installer also makes the setup file and copies it to installer\.
param([switch]$NoStart, [switch]$Test, [switch]$Installer)
$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
$logs = Join-Path $root 'logs'
New-Item -ItemType Directory -Force $logs | Out-Null
$log = Join-Path $logs 'build.log'
$exe = Join-Path $root 'target\release\niwcast.exe'

function Say($text) { Write-Host $text; Add-Content -Path $log -Value $text -Encoding utf8 }
Set-Content -Path $log -Value "Niwcast build $(Get-Date -Format s)" -Encoding utf8

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Say 'Rust is missing. Install it from https://rustup.rs and run this again.'
    exit 1
}

# Only the copy built in this folder is stopped, because Windows locks a running .exe.
$helper = Join-Path $root 'target\release\niwcast-dictation-helper.exe'
Get-Process niwcast, niwcast-dictation-helper -ErrorAction SilentlyContinue | Where-Object { $_.Path -in $exe, $helper } | Stop-Process -Force

function Cargo-Logged([string]$arguments) {
    # cmd merges the output, so Windows PowerShell does not treat progress lines as errors.
    & cmd.exe /d /c "cargo $arguments 2>&1" | ForEach-Object { Say $_ }
    if ($LASTEXITCODE -ne 0) { Say "FAILED: cargo $arguments"; exit $LASTEXITCODE }
}

Push-Location $root
try {
    if ($Test) { Cargo-Logged 'test --workspace --locked' }
    Cargo-Logged 'build --release --locked -p niwcast -p niwcast-dictation-helper'
    if ($Installer) {
        # Tauri's own packaging tool, kept inside this folder.
        $version = '2.13.1'
        $tools = Join-Path $root 'target\tools'
        $env:PATH = "$(Join-Path $tools 'bin');$env:PATH"
        if (-not (Test-Path (Join-Path $tools "$version.txt"))) {
            Cargo-Logged "install tauri-cli --version $version --locked --root `"$tools`""
            Set-Content (Join-Path $tools "$version.txt") $version
        }
        # The speech program goes in beside niwcast.exe. It is copied first, as packaging writes to target\release.
        $speech = Join-Path $root 'target\speech'
        New-Item -ItemType Directory -Force $speech | Out-Null
        foreach ($file in 'niwcast-dictation-helper.exe', 'sherpa-onnx-c-api.dll', 'onnxruntime.dll') {
            Copy-Item (Join-Path $root "target\release\$file") $speech -Force
        }
        Cargo-Logged 'tauri build --bundles nsis --config src-tauri/installer.conf.json -- --locked'
        $made = Get-ChildItem (Join-Path $root 'target\release\bundle\nsis\*-setup.exe') | Sort-Object LastWriteTime | Select-Object -Last 1
        New-Item -ItemType Directory -Force (Join-Path $root 'installer') | Out-Null
        Copy-Item $made.FullName (Join-Path $root 'installer') -Force
        Say "Setup file: $(Join-Path $root "installer\$($made.Name)")"
    }
} finally { Pop-Location }

Say "Built $exe"
if (-not $NoStart) {
    Start-Process $exe
    Say 'Niwcast is running. Press Alt+Space to open it, or Alt+Shift+Space while another app holds Alt+Space.'
    Say "App log: $env:LOCALAPPDATA\app.niwcast.launcher\logs\niwcast.log"
}
