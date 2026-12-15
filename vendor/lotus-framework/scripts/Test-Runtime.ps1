#Requires -Version 7
[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$manifestName = 'runtime-manifest.json'
$items = @(Get-ChildItem -LiteralPath $root -Force -Recurse)
$link = $items | Where-Object { $_.Attributes -band [IO.FileAttributes]::ReparsePoint } | Select-Object -First 1
if ($link) { throw "Framework snapshot contains a link: $($link.FullName)" }

$manifest = Get-Content -LiteralPath (Join-Path $root $manifestName) -Raw | ConvertFrom-Json -AsHashtable
if ($manifest.schema -ne 1 -or $manifest.revision -cnotmatch '\A[0-9a-f]{40}\z' -or !$manifest.files.Count) {
    throw 'Invalid framework runtime manifest.'
}
$paths = @($items | Where-Object { !$_.PSIsContainer } | ForEach-Object {
    [IO.Path]::GetRelativePath($root, $_.FullName).Replace('\', '/')
})
$difference = Compare-Object -ReferenceObject (@($manifest.files.Keys) + $manifestName) -DifferenceObject $paths -CaseSensitive
if ($difference) {
    $changed = ($difference | ForEach-Object { "$($_.SideIndicator) $($_.InputObject)" }) -join ', '
    throw "Framework snapshot file list differs: $changed"
}

$readme = [IO.File]::ReadAllText((Join-Path $root 'README.md'))
if ($readme -cnotmatch ('(?m)^The runtime crates come from Lotus Framework revision `{0}`\.\r?$' -f $manifest.revision)) {
    throw 'Framework snapshot README and manifest revisions differ.'
}
foreach ($entry in $manifest.files.GetEnumerator()) {
    $path = Join-Path $root $entry.Key
    $hash = if ($entry.Key -match '(^|/)(Cargo\.lock|LICENSE|[^/]+\.(iss|md|ps1|rs|svg|toml|txt))$') {
        $bytes = [Text.Encoding]::UTF8.GetBytes([IO.File]::ReadAllText($path).Replace("`r`n", "`n"))
        [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($bytes))
    } else {
        (Get-FileHash -LiteralPath $path).Hash
    }
    if ($hash -cne $entry.Value) { throw "Framework snapshot content differs: $($entry.Key)" }
}

Write-Output "Verified $($manifest.files.Count) snapshot files at $($manifest.revision) in $root"
