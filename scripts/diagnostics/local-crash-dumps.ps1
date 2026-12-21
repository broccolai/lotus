#requires -Version 5.1
# Local only. Never enable global error reporting, debugging or upload.
[CmdletBinding()]
param([ValidateSet('Status','Enable','Undo')] [string]$Action = 'Status')
$ErrorActionPreference = 'Stop'
if (![Environment]::Is64BitProcess) { throw 'Use 64-bit PowerShell.' }
$write = $Action -ne 'Status'
if ($write -and !(New-Object Security.Principal.WindowsPrincipal(
    [Security.Principal.WindowsIdentity]::GetCurrent()
)).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'Run Enable or Undo as administrator.'
}

$base = 'SOFTWARE\Microsoft\Windows\Windows Error Reporting\LocalDumps'
$names = 'lotus-shell.exe','lotus.exe','lotus-settings.exe'
$root = [Microsoft.Win32.Registry]::LocalMachine
function Read-Config($name) {
    $key = $root.OpenSubKey("$base\$name")
    if (!$key) { return 'Absent' }
    try {
        if ($key.SubKeyCount -ne 0 -or $key.ValueCount -ne 3 -or
            $key.GetValue('DumpType') -ne 1 -or $key.GetValue('DumpCount') -ne 3 -or
            $key.GetValue('DumpFolder', $null, 'DoNotExpandEnvironmentNames') -cne "%LOCALAPPDATA%\Lotus\crashes\$name" -or
            $key.GetValueKind('DumpType') -ne 'DWord' -or $key.GetValueKind('DumpCount') -ne 'DWord' -or
            $key.GetValueKind('DumpFolder') -ne 'ExpandString') { return 'Other' }
        return 'Enabled'
    } finally { $key.Dispose() }
}

foreach ($name in $names) {
    $state = Read-Config $name
    if ($write -and $state -eq 'Other') { throw "Preserving existing dump settings for $name." }
    if (!$write) { "$name $state" }
}
if (!$write) { return }

$created = @()
try {
    foreach ($name in $names) {
        $state = Read-Config $name
        if ($state -eq 'Other') { throw "Settings changed for $name." }
        if ($Action -eq 'Enable' -and $state -eq 'Absent') {
            $key = $root.CreateSubKey("$base\$name")
            try {
                if ($key.ValueCount -or $key.SubKeyCount) { throw "Unexpected settings for $name." }
                $created += $name
                $key.SetValue('DumpFolder', "%LOCALAPPDATA%\Lotus\crashes\$name", 'ExpandString')
                $key.SetValue('DumpCount', 3, 'DWord')
                $key.SetValue('DumpType', 1, 'DWord')
            } finally { $key.Dispose() }
            if ((Read-Config $name) -ne 'Enabled') { throw "Could not verify $name." }
        } elseif ($Action -eq 'Undo' -and $state -eq 'Enabled') {
            $root.DeleteSubKey("$base\$name")
        }
        "$name $(Read-Config $name)"
    }
} catch {
    foreach ($name in $created) {
        $root.DeleteSubKey("$base\$name", $false)
    }
    throw
}
