#requires -Version 5.1
# Build the disposable C dock in guest scratch space only. Never run it here.
[CmdletBinding()]
param([Parameter(Mandatory)][ValidateSet('2.0.0-pre.15')][string] $Version)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$lab = 'C:\LotusLab'
$stage = "$lab\rollback-C"
$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$principal = [Security.Principal.WindowsPrincipal]::new($identity)
if ([Environment]::MachineName -ne 'LOTUSLAB' -or $identity.Name -ne 'LOTUSLAB\Tester' -or
    $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator) -or
    ![Environment]::Is64BitProcess -or $PSScriptRoot -ne $lab -or
    $env:LOCALAPPDATA -ne [Environment]::GetFolderPath('LocalApplicationData') -or
    $Version -cne '2.0.0-pre.15') {
    throw 'Requires non-elevated LOTUSLAB\Tester in 64-bit Windows PowerShell at C:\LotusLab.'
}

function Assert-OrdinaryItem([string]$Path, [bool]$Directory) {
    $item = Get-Item -Force -LiteralPath $Path
    if ($item.PSIsContainer -ne $Directory -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Unexpected type or link at $Path"
    }
}

Assert-OrdinaryItem $lab $true
Assert-OrdinaryItem "$lab\guest-only" $false
Assert-OrdinaryItem $stage $true
Assert-OrdinaryItem "$stage\lotus-shell.exe" $false
Assert-OrdinaryItem "$stage\lotus-settings.exe" $false
if (@(Get-ChildItem -LiteralPath $stage -Force).Count -ne 2) {
    throw 'Start with only the two pinned C inputs. Never overwrite an existing dock or marker.'
}
$compiler = Join-Path ([Environment]::GetFolderPath('Windows')) 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
Assert-OrdinaryItem $compiler $false
$source = "$lab\rollback-C-only.cs"
$dock = "$stage\lotus.exe"
$marker = "$stage\lotus-health.pending"
$code = @'
using System;
using System.IO;
using System.Security.Principal;

internal static class FailedDock
{
    public static int Main(string[] args)
    {
        string path = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
            @"Programs\Lotus\releases\2.0.0-pre.15\lotus.exe");
        if (!String.Equals(Environment.MachineName, "LOTUSLAB", StringComparison.OrdinalIgnoreCase)
            || !String.Equals(WindowsIdentity.GetCurrent().Name, @"LOTUSLAB\Tester", StringComparison.OrdinalIgnoreCase)
            || !String.Equals(typeof(FailedDock).Assembly.Location, path, StringComparison.OrdinalIgnoreCase)
            || !File.Exists(@"C:\LotusLab\guest-only")
            || args.Length != 1 || args[0] != "--standalone-shell"
            || Environment.GetEnvironmentVariable("LOTUS_STANDALONE_SIGN_IN") != "1"
            || Environment.GetEnvironmentVariable("LOTUS_SUPERVISOR_VERSION") != "2.0.0-pre.15")
            return 0;
        // Exit before window creation or readiness. The supervisor records each status.
        return 86;
    }
}
'@

function Write-NewAscii([string]$Path, [string]$Contents) {
    $stream = [IO.File]::Open($Path, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write, [IO.FileShare]::None)
    try {
        $bytes = [Text.Encoding]::ASCII.GetBytes($Contents)
        $stream.Write($bytes, 0, $bytes.Length)
        $stream.Flush($true)
    } finally {
        $stream.Dispose()
    }
}

Write-NewAscii $source $code
& $compiler /nologo /noconfig /target:winexe /platform:x64 /optimize+ /debug- "/out:$dock" $source
if ($LASTEXITCODE -ne 0) { throw "Guest compiler failed with status $LASTEXITCODE. Restore the checkpoint." }
Assert-OrdinaryItem $dock $false
Write-NewAscii $marker $Version
Get-ChildItem -LiteralPath $stage -File | Sort-Object Name | Get-FileHash -Algorithm SHA256 |
    ForEach-Object { '{0}  {1}' -f $_.Hash, [IO.Path]::GetFileName($_.Path) }
