# Installs (or removes) herdr-fluid into the app home.
#   .\scripts\install.ps1              copy layouts and mods in, and write standalone defaults
#   .\scripts\install.ps1 -Uninstall   remove them again
#   .\scripts\install.ps1 -Quiet       kept for compatibility (defaults are already quiet)
# Home: $env:HERDR_APP_HOME, else ~/.config/herdr-app. The app hot-reloads; nothing is switched
# for you: pick the layout with ctrl-shift-l or `herdr-app do layout.switch --name herdr-fluid`.
param([switch]$Uninstall, [switch]$Quiet)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$home_ = if ($env:HERDR_APP_HOME) { $env:HERDR_APP_HOME } else { Join-Path $HOME '.config/herdr-app' }
if (-not (Test-Path $home_)) { throw "Herdr home not found: $home_" }

$layouts = Get-ChildItem (Join-Path $root 'layouts') -Filter *.json
$themes = @(Get-ChildItem (Join-Path $root 'themes') -Filter *.json -ErrorAction SilentlyContinue)
$mods = Get-ChildItem (Join-Path $root 'mods') -Directory | Where-Object { $_.Name -notlike '_*' }
$shared = @(Get-ChildItem (Join-Path $root 'mods\_shared') -File -ErrorAction SilentlyContinue)
$utf8 = New-Object System.Text.UTF8Encoding $false   # Herdr's JSON parser rejects a byte-order mark

if ($Uninstall) {
    foreach ($l in $layouts) { Remove-Item (Join-Path $home_ "layouts/$($l.Name)") -Force -ErrorAction SilentlyContinue }
    foreach ($th in $themes) { Remove-Item (Join-Path $home_ "themes/$($th.Name)") -Force -ErrorAction SilentlyContinue }
    foreach ($m in $mods) { Remove-Item (Join-Path $home_ "mods/$($m.Name)") -Recurse -Force -ErrorAction SilentlyContinue }
    Write-Host "Removed herdr-fluid from $home_"
    return
}

# A fresh Herdr home has no layouts/ or mods/ folder yet.
New-Item -ItemType Directory -Force (Join-Path $home_ 'layouts'), (Join-Path $home_ 'mods'), (Join-Path $home_ 'themes') | Out-Null
# herdr-fluid ships only its own layout; clear stock layouts copied by older installs.
foreach ($old in 'main', 'terminals', 'win98') {
    Remove-Item (Join-Path $home_ "layouts/$old.json") -Force -ErrorAction SilentlyContinue
    Remove-Item (Join-Path $home_ "layouts/.state/$old.json") -Force -ErrorAction SilentlyContinue
}
Remove-Item (Join-Path $home_ 'layouts/win98.svg') -Force -ErrorAction SilentlyContinue
foreach ($l in $layouts) { Copy-Item $l.FullName (Join-Path $home_ "layouts/$($l.Name)") -Force }
foreach ($th in $themes) { Copy-Item $th.FullName (Join-Path $home_ "themes/$($th.Name)") -Force }
foreach ($m in $mods) {
    $dest = Join-Path $home_ "mods/$($m.Name)"
    New-Item -ItemType Directory -Force $dest | Out-Null
    Copy-Item (Join-Path $m.FullName '*') $dest -Recurse -Force
    # Mods are self-contained folders: copy each shared module the mod imports, and what those import.
    $copied = @{}
    do {
        $added = $false
        foreach ($s in $shared) {
            if ($copied[$s.Name]) { continue }
            if (Select-String -Path (Join-Path $dest '*.js') -Pattern ([regex]::Escape("./$($s.Name)")) -Quiet) {
                Copy-Item $s.FullName $dest -Force
                $copied[$s.Name] = $true
                $added = $true
            }
        }
    } while ($added)
}

# Where the mods find the herdr-fluid CLI.
$cliHome = Join-Path $HOME '.herdr-fluid'
New-Item -ItemType Directory -Force $cliHome | Out-Null
[System.IO.File]::WriteAllText((Join-Path $cliHome 'cli.json'), (@{ dir = (Join-Path $root 'fluid') } | ConvertTo-Json -Compress), $utf8)
Write-Host "Installed herdr-fluid into $home_"

# herdr-fluid is its own build: no upstream updates, no usage reporting, and Ctrl+, opens its own Settings.
$file = Join-Path $home_ 'settings.json'
$settings = if (Test-Path $file) { Get-Content $file -Raw | ConvertFrom-Json } else { [pscustomobject]@{} }
if (Test-Path $file) { Copy-Item $file "$file.bak-fluid" -Force }
$settings | Add-Member -NotePropertyName telemetry -NotePropertyValue $false -Force
$settings | Add-Member -NotePropertyName updates -NotePropertyValue 'off' -Force
# The app's JSON parser rejects a byte-order mark, which Windows PowerShell 5.1's Set-Content -Encoding UTF8 writes.
[System.IO.File]::WriteAllText($file, ($settings | ConvertTo-Json -Depth 10), $utf8)

$keysFile = Join-Path $home_ 'keys.json'
if (Test-Path $keysFile) {
    $keys = Get-Content $keysFile -Raw | ConvertFrom-Json
    $binding = $keys.global.PSObject.Properties['ctrl-,']
    if (-not $binding -or $binding.Value -eq 'app.settings') {
        $keys.global | Add-Member -NotePropertyName 'ctrl-,' -NotePropertyValue ([pscustomobject]@{ command = 'fluid-chrome.settings' }) -Force
        [System.IO.File]::WriteAllText($keysFile, ($keys | ConvertTo-Json -Depth 10), $utf8)
    }
}
Write-Host 'Standalone defaults written: updates off, telemetry off, Settings routed to herdr-fluid.'
