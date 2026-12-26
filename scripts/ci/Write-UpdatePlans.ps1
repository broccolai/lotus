# Publish one exact, directional compatibility declaration for each recent source.
# Older clients do not recognize this name and safely stage for next sign-in.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Version,
    [Parameter(Mandatory)][string]$Destination
)
$ErrorActionPreference = 'Stop'
$pattern = '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$'
if ($Version -notmatch $pattern) { throw 'Invalid release version' }

function Read-GitLines {
    $result = git @args
    if ($LASTEXITCODE -ne 0) { throw "git $args failed" }
    $result
}

function Get-LotusContracts([string]$revision) {
    $value = (Read-GitLines show "$($revision):installer/live-contracts.json") -join "`n" | ConvertFrom-Json
    foreach ($field in 'supervisorDock','dockSettings') {
        if ($value.$field -isnot [int] -and $value.$field -isnot [long] -or $value.$field -lt 1) {
            throw "Missing or invalid contract $field at $revision"
        }
    }
    $value
}

# The tracker, task buttons and installed launcher resolution run in lotus.exe.
# Keep this list exact. Adjacent startup and identity helpers have other consumers.
$dockSources = @(
    'shell/core/src/application/catalog.rs'
    'shell/core/src/application/installed.rs'
    'shell/core/src/dock.rs'
    'shell/core/src/window.rs'
    'windows/native/src/applications/activation/restore.rs'
    'windows/native/src/applications/catalog/resolver.rs'
    'windows/native/src/applications/identity.rs'
    'windows/native/src/applications/tiling/drag.rs'
    'windows/native/src/applications/window_tracker.rs'
    'windows/native/src/applications/window_tracker/enumeration.rs'
    'windows/native/src/applications/window_tracker/events.rs'
    'windows/native/src/window/dock.rs'
    'windows/native/src/window/status.rs'
)

# Mixed-use modules. Review the exact directional change, including any
# supervisor shortcut checks and wallpaper display queries.
$dockEdits = @{
    'shell/core/src/application.rs' = 'e5dab55bbd627f1c0105917d860c061dedaa0036 649d9959be4c9788ae2b2300b0b403aed6d6727c'
    'windows/native/src/applications/activation.rs' = '3688af2719b2051791591ce2927526ac64ff2f9f dd1dd219cb2ed44dd406d0df5216bcd81b0c0ccc'
    'windows/native/src/applications/tiling/board.rs' = '896dc01fe19988abed4f8925572a58e4f9357b76 3011e4eb1237475d93e1443744e8cd73cab41587'
    'windows/native/src/window/display.rs' = 'bfa13d92321fd2bb6893139969a25ac9b40d2cbe 8e5ca54082038cefd4659a7925a6816ed11a2c52'
}

function Get-ComponentPlan([string]$tag, $current) {
    $prior = Get-LotusContracts $tag
    $shell = $dock = $settings = $false
    $hostMatch = $current.supervisorDock -eq $prior.supervisorDock
    $uiMatch = $current.dockSettings -eq $prior.dockSettings
    # Use both names for moves between components. Unknown inputs affect all.
    foreach ($change in (Read-GitLines diff --no-renames --raw --no-abbrev $tag HEAD --)) {
        $metadata, $file = $change -split "`t", 2
        if (!$file) { throw "Invalid Git change for $tag" }
        if ($file -eq 'installer/lotus.iss' -or
            $file -match '^shell/core/src/settings/(codec|compatibility|store|model)\.rs$') {
            # Setup and persisted-state migrations need a complete handoff.
            return 'wait-changed-wait'
        }
        if ($file -match '^(\.github/|docs/|scripts/|tools/|[^/]+\.md$)' -or
            $file -in 'installer/live-contracts.json','installer/standalone-setup.txt') { continue }
        if ($file -in 'Cargo.toml','Cargo.lock') {
            # Only ignore the workspace version bump. A dependency change counts.
            $before = (Read-GitLines show "$($tag):$file") -join "`n"
            $after = (Read-GitLines show "HEAD:$file") -join "`n"
            $oldVersion = $tag.Substring(1)
            if ($before.Replace(('version = "{0}"' -f $oldVersion), 'version = "_"') -ceq
                $after.Replace(('version = "{0}"' -f $Version), 'version = "_"')) { continue }
        }
        if ($file -match '^features/settings/') { $settings = $true; continue }
        if ($file -match '^(shell/app/src/supervisor/|windows/native/src/desktop/host/|vendor/nickel-uwu/)') {
            $shell = $true
            continue
        }
        if ($file -match '^(shell/app/src/|features/(dock|search|media|switcher)/|windows/native/src/(applications/catalog/(cache|sources)\.rs$|desktop/(notification_area[./]|work_area\.rs)|graphics[./]|input[./]|media[./]))') {
            $dock = $true
            continue
        }
        if ($file -cin $dockSources -or ($file -cin $dockEdits.Keys -and
            $metadata -ceq ":100644 100644 $($dockEdits[$file]) M")) {
            $dock = $true
            continue
        }
        # Dock surfaces own these window messages. They never cross the supervisor or Settings protocols.
        if ($file -match '^windows/native/src/window/(events|procedure|procedure/pointer_capture)\.rs$') {
            $dock = $true
            continue
        }
        if ($file -match '^shell/settings-protocol/') {
            $uiMatch = $false
            $settings = $dock = $true
            continue
        }
        if ($file -eq 'windows/native/src/desktop/host.rs') { $hostMatch = $false }
        $shell = $dock = $settings = $true
    }
    $hostState = if (!$hostMatch) { 'wait' } elseif ($shell) { 'live' } else { 'same' }
    $dockState = if ($dock -or !$hostMatch -or !$uiMatch) { 'changed' } else { 'same' }
    $uiState = if (!$uiMatch) { 'wait' } elseif ($settings) { 'live' } else { 'same' }
    "$hostState-$dockState-$uiState"
}

$current = Get-LotusContracts HEAD
$tags = Read-GitLines tag --merged HEAD --sort=-creatordate --list 'v*'
foreach ($tag in ($tags | Where-Object { $_ -ne "v$Version" -and $_.Substring(1) -match $pattern } | Select-Object -First 20)) {
    if (!(Read-GitLines ls-tree --name-only $tag -- installer/live-contracts.json)) { continue }
    $flags = Get-ComponentPlan $tag $current
    $name = "lotus-v$Version-from-$($tag.Substring(1))-$flags.txt"
    Set-Content -LiteralPath (Join-Path $Destination $name) -Value $flags -Encoding ascii
}
