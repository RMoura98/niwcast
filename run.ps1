# Builds Niwcast, starts it, and saves everything to logs\. Run it from any folder:
#   powershell -ExecutionPolicy Bypass -File run.ps1
# -Installer also makes the setup file and copies it to installer\.
# -Signed <folder>, after -Installer, makes the setup file again around the signed programs in that folder.
param([switch]$NoStart, [switch]$Test, [switch]$Installer, [string]$Signed)
$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
$logs = Join-Path $root 'logs'
New-Item -ItemType Directory -Force $logs | Out-Null
$log = Join-Path $logs 'build.log'
$exe = Join-Path $root 'target\release\niwcast.exe'
$stamp = Join-Path $root 'target\paths.txt'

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

# The compiler writes the folders it builds in, and with them the Windows user name, into the programs. Ones that others get don't have them.
function Hide-Paths {
    Cargo-Logged 'fetch --locked' # So that the folder with the sources is there.
    $cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
    $src = @(Get-ChildItem (Join-Path $cargo 'registry\src') -Directory)[0].FullName
    $short = (New-Object -ComObject Scripting.FileSystemObject).GetFolder($src).ShortPath
    # Cargo splits these at the character 31, so a folder may have a space in its name.
    $env:CARGO_ENCODED_RUSTFLAGS = @("--remap-path-prefix=$src=crates", "--remap-path-prefix=$cargo=cargo", "--remap-path-prefix=$root=niwcast", '-Clink-arg=/PDBALTPATH:%_PDB%') -join [char]31
    # The C code, by both forms of the path.
    $env:CL = "`"/d1trimfile:$src\\`" `"/d1trimfile:$short\\`""
    if ($env:CL -ne $(if (Test-Path $stamp) { Get-Content $stamp -Raw })) { Cargo-Logged 'clean --release -p aws-lc-sys'; New-Item -ItemType Directory -Force (Split-Path $stamp) | Out-Null; [IO.File]::WriteAllText($stamp, $env:CL) }
}
# Stops when a finished program still names the person's folders.
function Assert-NoPaths([string[]]$files) {
    foreach ($file in $files) {
        $bytes = [IO.File]::ReadAllBytes($file)
        foreach ($text in [Text.Encoding]::GetEncoding(28591).GetString($bytes), [Text.Encoding]::Unicode.GetString($bytes), [Text.Encoding]::Unicode.GetString($bytes, 1, $bytes.Length - 1)) {
            foreach ($private in $env:USERPROFILE, $root) {
                if ($text.IndexOf($private, [StringComparison]::OrdinalIgnoreCase) -ge 0) { Say "FAILED: $(Split-Path $file -Leaf) contains the path of a folder on this PC."; exit 1 }
            }
        }
    }
}

Push-Location $root
try {
    if ($Test) { Cargo-Logged 'test --workspace --locked' }
    if ($Installer) { Hide-Paths }
    if (-not $Signed) { Cargo-Logged 'build --release --locked -p niwcast -p niwcast-dictation-helper' }
    if ($Installer -or $Signed) {
        # Tauri's own packaging tool, kept inside this folder.
        $version = '2.13.1'
        $tools = Join-Path $root 'target\tools'
        $env:PATH = "$(Join-Path $tools 'bin');$env:PATH"
        if (-not (Test-Path (Join-Path $tools "$version.txt"))) {
            Cargo-Logged "install tauri-cli --version $version --locked --root `"$tools`""
            Set-Content (Join-Path $tools "$version.txt") $version
        }
        if ($Signed) { 'niwcast.exe', 'niwcast-dictation-helper.exe' | ForEach-Object { Copy-Item (Join-Path $Signed $_) (Join-Path $root 'target\release') -Force } }
        # The speech program goes in beside niwcast.exe. It is copied first, as packaging writes to target\release.
        $speech = Join-Path $root 'target\speech'
        New-Item -ItemType Directory -Force $speech | Out-Null
        foreach ($file in 'niwcast-dictation-helper.exe', 'sherpa-onnx-c-api.dll', 'onnxruntime.dll') {
            Copy-Item (Join-Path $root "target\release\$file") $speech -Force
        }
        # Tauri otherwise writes a mark into niwcast.exe, which would break its signature.
        if ($Signed) { Cargo-Logged 'tauri bundle --bundles nsis --config src-tauri/installer.conf.json --no-binary-patching' }
        else { Cargo-Logged 'tauri build --bundles nsis --config src-tauri/installer.conf.json -- --locked' }
        Assert-NoPaths ('niwcast.exe', 'niwcast-dictation-helper.exe' | ForEach-Object { Join-Path $root "target\release\$_" })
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
