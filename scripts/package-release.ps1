# Packages herdr-fluid for GitHub Releases.
#   .\scripts\package-release.ps1
# Input: dist\herdr-fluid\herdr-fluid.exe (from scripts\build-app.ps1)
# Output: dist\release\herdr-fluid-1.0.0-windows-x64.zip
#
# The zip is laid out like this repository so the extracted package can install itself:
#   .\scripts\install-app.ps1
param(
    [string]$Version = '1.0.0',
    [string]$Configuration = 'windows-x64'
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$distApp = Join-Path $root 'dist\herdr-fluid'
$release = Join-Path $root 'dist\release'
$name = "herdr-fluid-$Version-$Configuration"
$stage = Join-Path $release "$name.stage-$([guid]::NewGuid().ToString('N'))"
$zip = Join-Path $release "$name.zip"

if (-not (Test-Path -LiteralPath (Join-Path $distApp 'herdr-fluid.exe'))) {
    throw "dist\herdr-fluid\herdr-fluid.exe not found. Run scripts\build-app.ps1 first."
}
New-Item -ItemType Directory -Force $release | Out-Null
if (Test-Path -LiteralPath $zip) { Remove-Item -LiteralPath $zip -Force }

try {
    New-Item -ItemType Directory -Force $stage | Out-Null
    New-Item -ItemType Directory -Force (Join-Path $stage 'dist\herdr-fluid') | Out-Null
    Get-ChildItem -LiteralPath $distApp -Force | Copy-Item -Destination (Join-Path $stage 'dist\herdr-fluid') -Recurse -Force
    foreach ($dir in 'layouts', 'mods', 'themes', 'fluid', 'docs') {
        if (Test-Path -LiteralPath (Join-Path $root $dir)) {
            Copy-Item -LiteralPath (Join-Path $root $dir) -Destination (Join-Path $stage $dir) -Recurse -Force
        }
    }
    # Keep only the runtime/attribution docs; omit dev screenshots and huge docs from the binary package.
    Remove-Item -LiteralPath (Join-Path $stage 'docs\assets') -Recurse -Force -ErrorAction SilentlyContinue
    New-Item -ItemType Directory -Force (Join-Path $stage 'scripts') | Out-Null
    foreach ($script in 'install.ps1', 'install-app.ps1', 'shortcut-aumid.ps1') {
        Copy-Item -LiteralPath (Join-Path $root "scripts\$script") -Destination (Join-Path $stage 'scripts') -Force
    }
    foreach ($file in 'README.md', 'CHANGELOG.md', 'LICENSE', 'NOTICE', 'THIRD-PARTY-NOTICES') {
        if (Test-Path -LiteralPath (Join-Path $root $file)) {
            Copy-Item -LiteralPath (Join-Path $root $file) -Destination $stage -Force
        }
    }
    Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip -CompressionLevel Optimal
} finally {
    if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
}
Write-Host "Packaged $zip"
