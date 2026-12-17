# An isolated Herdr instance for testing save/load: its own app home AND its own herdr-core session.
# (A new window with only its own app home still shares the default core, i.e. your real spaces.)
#
#   .\scratch.ps1 up [-App <herdr-app.exe>] [-Seed <dir>]   starts it (default: the installed app; -App e.g. a fork
#                        build; -Seed: files copied into its home first, e.g. layouts/, mods/, shared.json),
#                        verifies isolation, prints {"session","home","pids"} as JSON
#   .\scratch.ps1 down   -StateDir <home>   stops exactly the processes `up` started and deletes its files
#
# Use the printed values as env for the commands under test:  HERDR_APP_HOME=<home>  HC_SESSION=<session>
param(
    [Parameter(Mandatory)][ValidateSet('up', 'down')][string]$Action,
    [string]$StateDir,
    [string]$App,
    # Files copied into the scratch Herdr home before it starts (layouts/, mods/, shared.json, ...).
    [string]$Seed
)

$ErrorActionPreference = 'Stop'
$app = if ($App) { $App } else { Join-Path $env:LOCALAPPDATA 'Programs\herdr-app\herdr-app.exe' }
$hc = Join-Path $env:LOCALAPPDATA 'Programs\herdr-core\hc.exe'
$real = Join-Path $env:USERPROFILE '.config\herdr-app'

# Window processes only: `herdr-app do ...` and `herdr-app ls` are short-lived CLI calls with the same exe name.
function Get-AppPids {
    @(Get-CimInstance Win32_Process -Filter "Name='herdr-app.exe'" |
        Where-Object { $_.CommandLine -match 'herdr-app\.exe"?\s*$' } | ForEach-Object ProcessId)
}

function Get-SpaceIds([string]$appHome) {
    $saved = $env:HERDR_APP_HOME
    try {
        if ($appHome) { $env:HERDR_APP_HOME = $appHome } else { Remove-Item Env:HERDR_APP_HOME -ErrorAction SilentlyContinue }
        $ls = & $app ls | ConvertFrom-Json
        return @($ls.spaces | ForEach-Object id)
    } finally { if ($saved) { $env:HERDR_APP_HOME = $saved } else { Remove-Item Env:HERDR_APP_HOME -ErrorAction SilentlyContinue } }
}

if ($Action -eq 'up') {
    $session = 'fluid-scratch-' + [guid]::NewGuid().ToString('N').Substring(0, 6)
    $home_ = Join-Path $env:TEMP "herdr-fluid-scratch\$session"
    New-Item -ItemType Directory -Force $home_ | Out-Null
    if ($Seed) { Copy-Item (Join-Path $Seed '*') $home_ -Recurse -Force }

    $liveSpaces = Get-SpaceIds $null          # the real window, before we start anything
    $before = Get-AppPids

    $env:HERDR_APP_HOME = $home_
    $env:HC_SESSION = $session
    Start-Process -FilePath $app | Out-Null

    $sock = Join-Path $home_ 'herdr-app.sock'
    $deadline = (Get-Date).AddSeconds(30)
    while (-not (Test-Path -LiteralPath $sock) -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 250 }
    if (-not (Test-Path -LiteralPath $sock)) { throw "scratch window did not start (home: $home_)" }
    Start-Sleep -Seconds 1
    try { & $app do overlay.close *> $null } catch {}

    $pids = @(Get-AppPids | Where-Object { $before -notcontains $_ })
    $info = @{ session = $session; home = $home_; pids = $pids }
    $info | ConvertTo-Json -Compress | Set-Content (Join-Path $home_ 'scratch.json')

    # Isolation gate: the scratch window must not show any of the real spaces, and its core must be its own.
    $scratchSpaces = Get-SpaceIds $home_
    $shared = @($scratchSpaces | Where-Object { $liveSpaces -contains $_ })
    $coreDir = Join-Path $env:LOCALAPPDATA "herdr-core\$session"
    if ($shared.Count -gt 0 -or -not (Test-Path $coreDir) -or $pids.Count -eq 0) {
        & $PSCommandPath -Action down -StateDir $home_ | Out-Null
        throw "isolation check FAILED (shared spaces: $($shared.Count), own core dir: $(Test-Path $coreDir), new pids: $($pids.Count)); torn down"
    }
    $info | ConvertTo-Json -Compress
    return
}

# down: stop only what `up` recorded, never anything else.
$file = Join-Path $StateDir 'scratch.json'
if (-not (Test-Path $file)) { throw "no scratch.json in $StateDir" }
$s = Get-Content $file -Raw | ConvertFrom-Json
if ($s.home -ne $StateDir -or -not $s.home.StartsWith((Join-Path $env:TEMP 'herdr-fluid-scratch'))) { throw 'refusing: state does not point at a scratch home' }
foreach ($p in @($s.pids)) {
    # Re-verify before killing: the pid must still be a herdr-app window process (pids can be reused).
    if ($p -in (Get-AppPids)) { Stop-Process -Id $p -Force -ErrorAction SilentlyContinue }
}
$env:HC_SESSION = $s.session
& $hc server stop *> $null
Start-Sleep -Milliseconds 500
Remove-Item -Recurse -Force (Join-Path $env:LOCALAPPDATA "herdr-core\$($s.session)") -ErrorAction SilentlyContinue
Remove-Item -Recurse -Force $s.home -ErrorAction SilentlyContinue
Write-Output "scratch $($s.session) removed"
