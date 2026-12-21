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

function Get-ComponentPlan([string]$tag, $current) {
    $prior = Get-LotusContracts $tag
    $shell = $dock = $settings = $false
    $hostMatch = $current.supervisorDock -eq $prior.supervisorDock
    $uiMatch = $current.dockSettings -eq $prior.dockSettings
    # Use both names for moves between components. Unknown inputs affect all.
    foreach ($file in (Read-GitLines diff --no-renames --name-only $tag HEAD --)) {
        if ($file -match '^(\.github/|docs/|scripts/|tools/|installer/|[^/]+\.md$)') { continue }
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
        # Only the dock builds the installed search catalog and resolves window identities.
        if ($file -in 'shell/core/src/application/installed.rs','windows/native/src/applications/identity.rs') {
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
