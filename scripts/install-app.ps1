# Installs (or removes) the herdr-fluid desktop app.
#   .\scripts\install-app.ps1                 install dist/herdr-fluid into %LOCALAPPDATA%\Programs\herdr-fluid
#   .\scripts\install-app.ps1 -Uninstall      remove the folder and Start menu shortcut only
#   .\scripts\install-app.ps1 -Destination <dir> [-Source <dir>] [-StartMenu <dir>]
# Also runs scripts/install.ps1 for layouts, mods and standalone defaults, and makes the
# herdr-fluid layout the default in the shared home (~/.config/herdr-app).
# Stock Herdr and herdr-fluid share that home: do not run them at the same time.
param(
    [switch]$Uninstall,
    [string]$Destination = '',
    [string]$Source = '',
    [string]$StartMenu = ''
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
. (Join-Path $PSScriptRoot 'shortcut-aumid.ps1')
# Must match the process AppUserModelID the fluid binary sets for itself.
$fluidAumid = 'dev.herdr.fluid'
if (-not $Destination) { $Destination = Join-Path $env:LOCALAPPDATA 'Programs\herdr-fluid' }
if (-not $Source) { $Source = Join-Path $root 'dist\herdr-fluid' }
if (-not $StartMenu) { $StartMenu = [Environment]::GetFolderPath('Programs') }
$Destination = [IO.Path]::GetFullPath($Destination).TrimEnd('\')
$menu = Join-Path $StartMenu 'herdr-fluid.lnk'

$stockDir = [IO.Path]::GetFullPath((Join-Path $env:LOCALAPPDATA 'Programs\herdr-app'))
if ($Destination.TrimEnd('\') -ieq $stockDir.TrimEnd('\')) {
    throw "Refusing to install over stock Herdr ($stockDir)."
}

if ($Uninstall) {
    if (Test-Path -LiteralPath $menu) { Remove-Item -LiteralPath $menu -Force }
    if (Test-Path -LiteralPath $Destination) {
        try {
            Remove-Item -LiteralPath $Destination -Recurse -Force
        } catch {
            throw "Cannot remove ${Destination}: $_. Close herdr-fluid and run -Uninstall again."
        }
    }
    Write-Host "Removed herdr-fluid from $Destination and $menu"
    return
}

$Source = [IO.Path]::GetFullPath($Source)
if (-not (Test-Path -LiteralPath (Join-Path $Source 'herdr-fluid.exe'))) {
    throw "herdr-fluid.exe not found in $Source. Run scripts/build-app.ps1 first."
}

$stage = "$Destination.install-$([guid]::NewGuid().ToString('N'))"
$backup = "$Destination.old-$([guid]::NewGuid().ToString('N'))"
$installed = $false
try {
    New-Item -ItemType Directory -Path $stage -Force | Out-Null
    Get-ChildItem -LiteralPath $Source -Force | ForEach-Object {
        Copy-Item -LiteralPath $_.FullName -Destination $stage -Recurse -Force
    }
    # Renaming the folder leaves an already running app alive.
    New-Item -ItemType Directory -Force (Split-Path -Parent $Destination) | Out-Null
    if (Test-Path -LiteralPath $Destination) {
        Rename-Item -LiteralPath $Destination -NewName (Split-Path $backup -Leaf)
    }
    try {
        Rename-Item -LiteralPath $stage -NewName (Split-Path $Destination -Leaf)
    } catch {
        $installError = $_
        if (Test-Path -LiteralPath $backup) {
            try {
                Rename-Item -LiteralPath $backup -NewName (Split-Path $Destination -Leaf)
            } catch {
                throw "Installation failed: $installError. Could not restore the previous build at ${backup}: $_"
            }
        }
        throw $installError
    }
    $installed = $true
} finally {
    if (Test-Path -LiteralPath $stage) {
        Remove-Item -LiteralPath $stage -Recurse -Force
    }
    if ($installed -and (Test-Path -LiteralPath $backup)) {
        try { Remove-Item -LiteralPath $backup -Recurse -Force }
        catch { Write-Warning "Previous build remains at $backup. Remove it after quitting herdr-fluid." }
    }
}

$exe = Join-Path $Destination 'herdr-fluid.exe'
if (-not (Test-Path -LiteralPath $StartMenu)) { New-Item -ItemType Directory -Force $StartMenu | Out-Null }
$shell = New-Object -ComObject WScript.Shell
$link = $shell.CreateShortcut($menu)
$link.TargetPath = $exe
$link.WorkingDirectory = $env:USERPROFILE
$link.IconLocation = "$exe,0"
$link.Description = 'herdr-fluid'
$link.Save()
Set-ShortcutAppUserModelId -Path $menu -AppUserModelId $fluidAumid
$actualAumid = Get-ShortcutAppUserModelId -Path $menu
if ($actualAumid -ne $fluidAumid) {
    throw "Could not set AppUserModelID on $menu (got '$actualAumid', wanted '$fluidAumid')."
}

# Existing taskbar pins keep their old (unmarked) identity until their shortcut carries
# the same AUMID. Only touch pins that launch herdr-fluid.exe.
$pinsDir = Join-Path $env:APPDATA 'Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar'
if (Test-Path -LiteralPath $pinsDir) {
    Get-ChildItem -LiteralPath $pinsDir -Filter '*.lnk' -File -Force | ForEach-Object {
        $pin = $_
        try {
            $pinShell = New-Object -ComObject WScript.Shell
            $pinLink = $pinShell.CreateShortcut($pin.FullName)
            if ([IO.Path]::GetFileName($pinLink.TargetPath) -ieq 'herdr-fluid.exe') {
                Set-ShortcutAppUserModelId -Path $pin.FullName -AppUserModelId $fluidAumid
                Write-Host "Updated taskbar pin: $($pin.FullName)"
            }
        } catch {
            Write-Warning "Could not update taskbar pin $($pin.FullName): $_"
        }
    }
}

$home_ = if ($env:HERDR_APP_HOME) { $env:HERDR_APP_HOME } else { Join-Path $HOME '.config/herdr-app' }
if (-not (Test-Path -LiteralPath $home_)) { New-Item -ItemType Directory -Force $home_ | Out-Null }
& (Join-Path $PSScriptRoot 'install.ps1')

# Make herdr-fluid the layout the app opens with in this shared home.
$layoutFile = Join-Path $home_ 'layouts\herdr-fluid.json'
if (-not (Test-Path -LiteralPath $layoutFile)) { throw "Layout was not installed: $layoutFile" }
$sharedFile = Join-Path $home_ 'shared.json'
# JavaScriptSerializer, not ConvertFrom-Json: Windows PowerShell rejects objects with an empty key,
# and mods store some under "".
Add-Type -AssemblyName System.Web.Extensions
$json = New-Object System.Web.Script.Serialization.JavaScriptSerializer
$json.MaxJsonLength = [int]::MaxValue
$shared = $null
if (Test-Path -LiteralPath $sharedFile) {
    $raw = Get-Content -LiteralPath $sharedFile -Raw
    if ($raw -and $raw.Trim()) { $shared = $json.DeserializeObject($raw) }
}
if (-not ($shared -is [System.Collections.Generic.Dictionary[string, object]])) {
    $shared = New-Object 'System.Collections.Generic.Dictionary[string, object]'
}
if ($shared['layout'] -ne 'herdr-fluid') {
    $shared['layout'] = 'herdr-fluid'
    $utf8 = New-Object System.Text.UTF8Encoding $false
    [System.IO.File]::WriteAllText($sharedFile, $json.Serialize($shared), $utf8)
}

Write-Host "Installed herdr-fluid app to $Destination"
Write-Host "Start menu shortcut: $menu"
Write-Host "Shared home: $home_ (layout herdr-fluid is now the default)"
Write-Host "Note: stock Herdr and herdr-fluid share one home; do not run them at the same time."
