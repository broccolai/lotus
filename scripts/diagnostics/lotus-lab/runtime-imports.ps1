#Requires -Version 5.1
<#
.SYNOPSIS
  Read direct PE imports without running Lotus. Requires installed MSVC dumpbin.
.DESCRIPTION
  Directory is the build input, not necessarily a package. Optionally supply an
  extracted package directory to check for an exact same-directory DLL file.
  This does not verify architecture, versions, transitive imports, OS-provided
  API sets, or installer prerequisite checks. Inspect those separately.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory, Position = 0)] [string] $Directory,
    [string] $PackageDirectory
)

$ErrorActionPreference = 'Stop'
if (-not (Test-Path -LiteralPath $Directory -PathType Container)) {
    throw "Input directory does not exist: $Directory"
}
if ($PackageDirectory -and -not (Test-Path -LiteralPath $PackageDirectory -PathType Container)) {
    throw "Package directory does not exist: $PackageDirectory"
}

$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
if (-not (Test-Path -LiteralPath $vswhere -PathType Leaf)) {
    throw 'vswhere.exe not found; install MSVC tools to inspect imports.'
}
$dumpbin = @(& $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -find 'VC\Tools\MSVC\*\bin\Hostx64\x64\dumpbin.exe') | Select-Object -First 1
if ($LASTEXITCODE -ne 0 -or -not $dumpbin -or -not (Test-Path -LiteralPath $dumpbin -PathType Leaf)) {
    throw 'MSVC x64 dumpbin.exe not found via vswhere.'
}

Write-Output "Input directory: $((Resolve-Path -LiteralPath $Directory).ProviderPath)"
Write-Output "Dumpbin: $dumpbin"
if ($PackageDirectory) { Write-Output "Package directory: $((Resolve-Path -LiteralPath $PackageDirectory).ProviderPath)" }
else { Write-Output 'Package files: not checked (supply -PackageDirectory for an extracted package).' }
Write-Output 'Prerequisite checks: not automatically verified; inspect installer and packaging separately.'
Write-Output 'Coverage means exact package filename only; architecture, version, OS API sets and transitive imports are not verified.'

$failed = $false
foreach ($name in @('lotus.exe', 'lotus-shell.exe', 'lotus-settings.exe')) {
    $path = Join-Path $Directory $name
    Write-Output "`n${name}:"
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
        Write-Output '  MISSING input file'
        $failed = $true
        continue
    }
    $output = @(& $dumpbin /dependents $path 2>&1)
    if ($LASTEXITCODE -ne 0) {
        Write-Output "  ERROR: dumpbin failed (exit $LASTEXITCODE)"
        $output | ForEach-Object { Write-Output "  $_" }
        $failed = $true
        continue
    }
    $imports = @($output | ForEach-Object {
        if ("$_" -match '^\s+([^\s\\/]+\.dll)\s*$') { $Matches[1] }
    } | Sort-Object -Unique)
    $crt = @($imports | Where-Object { $_ -match '^(vcruntime|msvcp|msvcr|concrt|ucrtbase|api-ms-win-crt-|vccorlib)' })
    if ($crt.Count -eq 0) { Write-Output '  No matching direct CRT DLL imports found.' }
    foreach ($dll in $crt) {
        $coverage = 'package not checked'
        if ($PackageDirectory) {
            if (Test-Path -LiteralPath (Join-Path $PackageDirectory $dll) -PathType Leaf) { $coverage = 'exact filename present in package directory' }
            else { $coverage = 'exact filename absent from package directory' }
        }
        Write-Output "  $dll : $coverage; prerequisite coverage not verified"
    }
}
if ($failed) { exit 1 }
