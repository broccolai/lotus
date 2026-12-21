#requires -Version 5.1
# Per-user opt-in for future launches only. No process control or registry access.
[CmdletBinding()]
param(
    [ValidateSet('Status','Enable','Disable')][string] $Action = 'Status',
    [ValidateSet('DesktopView','DesktopOnly','Dock','Supervisor')][string] $Role = 'DesktopView'
)
$ErrorActionPreference = 'Stop'
$folder = Join-Path $env:LOCALAPPDATA 'Lotus\crashes\stacks'
$marker = Join-Path $folder "$Role.enabled"
function Test-StackMarker([string] $Path) {
    if (![IO.File]::Exists($Path)) { return $false }
    $item = Get-Item -LiteralPath $Path -Force
    if ($item.Length -ne 0 -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Unexpected marker. Inspect it manually: $Path"
    }
    return $true
}
if ($Action -eq 'Enable') {
    [void][IO.Directory]::CreateDirectory($folder)
    if (!(Test-StackMarker $marker)) {
        [IO.File]::Open($marker, 'CreateNew', 'Write', 'None').Dispose()
    }
    Write-Warning 'Future supervised launches of this role run under a debugger. Dumps contain private memory. Disable after diagnosis.'
} elseif ($Action -eq 'Disable') {
    if (Test-StackMarker $marker) {
        Remove-Item -LiteralPath $marker
    }
}
$used = @(1..3 | Where-Object { Test-Path -LiteralPath (Join-Path $folder "child-$_.dmp") }).Count
if ($used -eq 3) { Write-Warning 'All dump slots occupied. Move or delete a dump before the next crash.' }
foreach ($name in 'DesktopView','DesktopOnly','Dock','Supervisor') {
    [pscustomobject]@{
        Role = $name
        EnabledForFutureLaunches = Test-StackMarker (Join-Path $folder "$name.enabled")
        FreeSharedSlots = 3 - $used
    }
}
