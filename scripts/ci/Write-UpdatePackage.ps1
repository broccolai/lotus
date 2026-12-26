#Requires -Version 7
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Version,
    [Parameter(Mandatory)][string]$Stage,
    [Parameter(Mandatory)][string]$Destination
)
$ErrorActionPreference = 'Stop'
if ($Version -notmatch '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$') { throw 'Invalid release version' }
$contracts = Get-Content -Raw installer/live-contracts.json | ConvertFrom-Json
$owners = Import-PowerShellDataFile "$PSScriptRoot/UpdateModules.psd1"
$inputs = [Collections.Generic.Dictionary[string,string]]::new([StringComparer]::Ordinal)
foreach ($owner in $owners.Keys) {
    if ($owner -cnotin 'Shell','Dock','Settings','ShellAndDock','DockAndSettings') { throw "Unknown owner $owner" }
    foreach ($module in $owners[$owner]) {
        if ($inputs.ContainsKey($module)) { throw "Duplicate module $module" }
        $inputs[$module] = $owner
    }
}
function Get-Owner([string]$path) {
    # These interface definitions are compiled into both endpoints.
    if ($path -ceq 'windows/native/src/desktop/host.rs') { return 'ShellAndDock' }
    if ($path -cmatch '^shell/settings-protocol/') { return 'DockAndSettings' }
    $path = $path -creplace '\.rs$', ''
    while (!$inputs.ContainsKey($path)) {
        $slash = $path.LastIndexOf('/')
        if ($slash -lt 0) { return 'Shared' }
        $path = $path.Substring(0,$slash)
    }
    $inputs[$path]
}
function Get-Digest([string]$value) {
    [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData([Text.Encoding]::UTF8.GetBytes($value))).ToLowerInvariant()
}
function Get-PackageFile([string]$path) {
    [ordered]@{ size = (Get-Item -LiteralPath $path).Length; sha256 = (Get-FileHash -LiteralPath $path).Hash.ToLowerInvariant() }
}
# Semantic identities are independent of version resources and linker timestamps.
# Unclassified source inputs affect every component. Contracts alone permit mixing.
$parts = @{}
foreach ($key in 'shell','dock','settings','maintenance','profile') { $parts[$key] = [Text.StringBuilder]::new() }
$tree = git ls-tree -r HEAD
if ($LASTEXITCODE) { throw 'Cannot read component inputs' }
foreach ($line in $tree) {
    $entry, $file = $line.Split([char]9,2)
    if ($file -match '^(\.github/|docs/|scripts/|tools/|[^/]+\.md$)' -or $file -eq 'installer/standalone-setup.txt') { continue }
    if ($file -in 'Cargo.toml','Cargo.lock') {
        $contents = git show "HEAD:$file"
        if ($LASTEXITCODE) { throw "Cannot read $file" }
        $entry = Get-Digest (($contents -join [char]10).Replace(('version = "{0}"' -f $Version),'version = "_"'))
    }
    $identity = $file + ' ' + $entry + [char]10
    if ($file -eq 'installer/lotus.iss') { [void]$parts.maintenance.Append($identity); continue }
    if ($file -eq 'installer/live-contracts.json') { continue }
    if ($file -match '^shell/core/src/settings/(model|store|codec|compatibility)\.rs$') { [void]$parts.profile.Append($identity) }
    # Explicit channel contracts remain mandatory. Include changed wire definitions
    # in the component identity even if the contract number was unchanged.
    $owner = Get-Owner $file
    foreach ($key in 'shell','dock','settings') {
        if ($owner -eq 'Shared' -or $owner -match $key) { [void]$parts[$key].Append($identity) }
    }
}
[void]$parts.shell.Append("supervisorDock=$($contracts.supervisorDock)")
[void]$parts.dock.Append("supervisorDock=$($contracts.supervisorDock),dockSettings=$($contracts.dockSettings)")
[void]$parts.settings.Append("dockSettings=$($contracts.dockSettings)")
$components = [ordered]@{ shell = ''; dock = ''; settings = ''; supervisorDock = $contracts.supervisorDock; dockSettings = $contracts.dockSettings; profile = ''; maintenance = '' }
foreach ($key in $parts.Keys) {
    if (!$parts[$key].Length) { throw "No inputs for $key" }
    $components[$key] = Get-Digest ($parts[$key].ToString())
}
$notices = Join-Path $Stage 'lotus-notices.txt'
$licenses = @((Join-Path $Stage 'LICENSE'), (Join-Path $Stage 'THIRD_PARTY_NOTICES.md')) +
    @(Get-ChildItem (Join-Path $Stage 'licenses') -File | Sort-Object Name | Select-Object -ExpandProperty FullName)
$body = foreach ($license in $licenses) {
    [IO.Path]::GetFileName($license)
    [IO.File]::ReadAllText($license)
}
[IO.File]::WriteAllLines($notices,[string[]]$body,[Text.UTF8Encoding]::new($false))
$base = Join-Path $Destination "lotus-v$Version-update"
$archive = [IO.File]::Open("$base.gz",[IO.FileMode]::CreateNew)
try {
    $gzip = [IO.Compression.GZipStream]::new($archive,[IO.Compression.CompressionLevel]::Optimal)
    try {
        $files = foreach ($name in 'lotus-shell.exe','lotus.exe','lotus-settings.exe','lotus-notices.txt') {
            $path = Join-Path $Stage $name
            $inputFile = [IO.File]::OpenRead($path)
            try { $inputFile.CopyTo($gzip); Get-PackageFile $path } finally { $inputFile.Dispose() }
        }
    } finally { $gzip.Dispose() }
} finally { $archive.Dispose() }
$compressed = Get-PackageFile "$base.gz"
if ($compressed.size -gt 64MB -or ($files.size | Measure-Object -Sum).Sum -gt 192MB) { throw 'Bundle exceeds update limits' }
$channel = if ($Version.Contains('-')) { 'alpha' } else { 'stable' }
$manifest = [ordered]@{ format = 1; version = $Version; platform = 'windows-x86_64-26h2'; channel = $channel
    components = $components; archive = $compressed; files = $files }
[IO.File]::WriteAllText("$base.json",($manifest | ConvertTo-Json -Depth 5 -Compress),[Text.UTF8Encoding]::new($false))
Copy-Item -LiteralPath "$base.json" -Destination (Join-Path $Stage 'lotus-package.json')
