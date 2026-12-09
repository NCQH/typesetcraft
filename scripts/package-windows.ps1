$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')
if (-not $IsWindows) { throw 'Run this script with PowerShell 7 on Windows.' }
$version = (Select-String -Path Cargo.toml -Pattern '^version = "([^"]+)"' | Select-Object -First 1).Matches.Groups[1].Value
if (-not $version) { throw 'Missing workspace version' }
cargo build --locked --release -p typesetcraft -p typesetcraft-cli
if ($LASTEXITCODE -ne 0) { throw 'Release build failed' }
$out = Join-Path $PWD 'target/packages'
New-Item -ItemType Directory -Force $out | Out-Null
$stage = Join-Path $out ([guid]::NewGuid().ToString())
New-Item -ItemType Directory $stage | Out-Null
try {
    Copy-Item target/release/typesetcraft.exe,target/release/typesetcraft-cli.exe $stage
    Copy-Item LICENSE-MIT,LICENSE-APACHE,NOTICE,ATTRIBUTION.md $stage
    @'
TypesetCraft Windows x64 preview

Extract this entire ZIP, then open typesetcraft.exe. The CLI is typesetcraft-cli.exe.
Requires the Microsoft Visual C++ 2015-2022 x64 runtime if it is not already installed:
https://aka.ms/vs/17/release/vc_redist.x64.exe

Unsigned prototype: Windows may show a SmartScreen warning. No TeX or Typst is bundled.
Automatic Typst/TinyTeX downloads are not supported on Windows in this preview.
Install Typst or a TeX distribution separately and add its programs to PATH.
Windows process cancellation currently stops the direct child, not the entire process tree.
The Sample shortcut needs the source checkout; open a project folder or create a new project.
'@ | Set-Content (Join-Path $stage 'README-Windows.txt') -Encoding utf8
    & (Join-Path $stage 'typesetcraft-cli.exe') version
    if ($LASTEXITCODE -ne 0) { throw 'Packaged CLI smoke test failed' }
    & (Join-Path $stage 'typesetcraft-cli.exe') setup --help
    if ($LASTEXITCODE -ne 0) { throw 'Packaged setup smoke test failed' }
    $zip = Join-Path $out "typesetcraft_${version}_windows_x64.zip"
    Compress-Archive -Path "$stage/*" -DestinationPath $zip -Force
    $hash = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLowerInvariant()
    "$hash  $(Split-Path $zip -Leaf)" | Set-Content "$zip.sha256" -Encoding ascii
    Write-Host "Package: $zip"
} finally {
    Remove-Item -Recurse -Force $stage
}
