#requires -Version 5.1
<#
.SYNOPSIS
Reads one explicitly supplied Lotus log and prints only startup numeric fields.
.EXAMPLE
./read-startup-timings.ps1 -Path 'C:\example\lotus.log'
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true, Position = 0)]
    [string] $Path
)

$ErrorActionPreference = 'Stop'

function Convert-StartupEntry {
    param([string] $Header, [string] $Details)

    # write_entry emits a diagnostic header followed by exactly one details line.
    $pattern = '^\[\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}\.\d{3}\] version=\S+ pid=\d+ severity=diagnostic context=(desktop\.startup(?:\.selection|\.packaged|\.once)?) dropped_writes=\d+$'
    $match = [regex]::Match($Header, $pattern, [Text.RegularExpressions.RegexOptions]::CultureInvariant)
    if (-not $match.Success) { return }
    $context = $match.Groups[1].Value
    $fields = switch -CaseSensitive ($context) {
        'desktop.startup.selection' { @('selected', 'disabled', 'unknown', 'excluded', 'duplicates', 'unavailable', 'run', 'policy', 'folder', 'invalid_command', 'skipped_folder_item', 'discovery_ms') }
        'desktop.startup' { @('selected', 'accepted', 'failed', 'skipped', 'superseded', 'dispatch_ms') }
        'desktop.startup.once' { @('selected', 'accepted', 'failed', 'skipped') }
        'desktop.startup.packaged' { @('enumeration_ms', 'enumerated', 'selected', 'blocked', 'duplicates', 'unreadable', 'aliases_claimed', 'deferred', 'accepted', 'failed', 'skipped', 'dispatch_ms') }
    }

    $result = [ordered]@{ context = $context }
    foreach ($field in $fields) {
        # Only whole decimal tokens count; duplicates are ambiguous and unknown.
        $tokenPattern = '(?:^|\s)' + [regex]::Escape($field) + '=(\S*)(?=\s|$)'
        $values = [regex]::Matches($Details, $tokenPattern, [Text.RegularExpressions.RegexOptions]::CultureInvariant)
        $result[$field] = if ($values.Count -eq 1 -and $values[0].Groups[1].Value -cmatch '^[0-9]+$') { $values[0].Groups[1].Value } else { 'unknown' }
    }
    [pscustomobject] $result
}

function Read-StartupEntries {
    param([IO.TextReader] $Reader)

    $pending = $null
    while ($null -ne ($line = $Reader.ReadLine())) {
        if ($null -ne $pending) {
            Convert-StartupEntry -Header $pending -Details $line
            $pending = $null
        }
        # Retain every possible header so an adjacent header cannot be lost.
        if ($line.StartsWith('[')) { $pending = $line }
    }
    if ($null -ne $pending) { Convert-StartupEntry -Header $pending -Details '' }
}

try {
    if ([string]::IsNullOrWhiteSpace($Path)) { throw 'Invalid input.' }
    $inputFile = Get-Item -LiteralPath $Path -Force
    if ($inputFile -isnot [IO.FileInfo]) { throw 'Expected a file.' }
    $reader = [IO.StreamReader]::new($inputFile.FullName)
    try {
        foreach ($entry in (Read-StartupEntries -Reader $reader)) {
            $parts = foreach ($property in $entry.PSObject.Properties) {
                '{0}={1}' -f $property.Name, $property.Value
            }
            $parts -join ' '
        }
    } finally { $reader.Dispose() }
} catch {
    # Do not expose the supplied path or exception details.
    [Console]::Error.WriteLine('Unable to read the specified log file.')
    exit 1
}
