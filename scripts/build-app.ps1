# Builds herdr-fluid's own desktop app from the fork and stages it for install.
#   .\scripts\build-app.ps1
# Output: dist/herdr-fluid/ (herdr-fluid.exe + the runtime files stock Herdr ships beside its exe).
# Requires the fork's Rust toolchain prerequisites: Zig 0.16 and libclang (see fork/env.sh).

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$fork = Join-Path $root 'fork\herdr-app'
$dist = Join-Path $root 'dist\herdr-fluid'

# cargo needs Zig 0.16 (ghostty) and libclang (bindgen); reuse the repo tools unless already set.
$tools = Join-Path $root 'tools'
if (-not $env:ZIG) {
    $zig = Get-ChildItem (Join-Path $tools 'zig-*') -Directory -ErrorAction SilentlyContinue |
        ForEach-Object { Join-Path $_.FullName 'zig.exe' } |
        Where-Object { Test-Path -LiteralPath $_ } |
        Select-Object -First 1
    if ($zig) { $env:ZIG = $zig }
}
if (-not $env:LIBCLANG_PATH) {
    $clang = Join-Path $tools 'pylibclang\clang\native'
    if (Test-Path -LiteralPath $clang) { $env:LIBCLANG_PATH = $clang }
}

Push-Location $fork
try {
    cargo build --release -p herdr-app --bin herdr-app
    if ($LASTEXITCODE) { throw "herdr-fluid build failed (exit $LASTEXITCODE)." }
} finally {
    Pop-Location
}

$exe = Join-Path $fork 'target\release\herdr-app.exe'
if (-not (Test-Path -LiteralPath $exe)) { throw "Build produced no $exe" }

$parent = Split-Path -Parent $dist
New-Item -ItemType Directory -Force $parent | Out-Null
$stage = "$dist.stage-$([guid]::NewGuid().ToString('N'))"
try {
    New-Item -ItemType Directory -Force $stage | Out-Null
    Copy-Item -LiteralPath $exe -Destination (Join-Path $stage 'herdr-fluid.exe')
    # Stock's install folder ships LICENSE, THIRD-PARTY-NOTICES and an icon SVG beside the exe.
    Copy-Item -LiteralPath (Join-Path $fork 'LICENSE') -Destination $stage
    Copy-Item -LiteralPath (Join-Path $fork 'THIRD-PARTY-NOTICES') -Destination $stage
    Copy-Item -LiteralPath (Join-Path $fork 'assets\icons\herdr-fluid.svg') -Destination (Join-Path $stage 'herdr-fluid.svg')

    if (Test-Path -LiteralPath $dist) { Remove-Item -LiteralPath $dist -Recurse -Force }
    Rename-Item -LiteralPath $stage -NewName (Split-Path $dist -Leaf)
} finally {
    if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
}
Write-Host "Staged herdr-fluid app in $dist"
