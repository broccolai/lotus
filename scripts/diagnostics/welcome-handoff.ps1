#requires -Version 5.1
# Run from the selected user's account. Never elevate or launch the shell here.
[CmdletBinding(PositionalBinding = $false)]
param(
    [ValidateSet('Preview', 'Enable', 'Undo')]
    [string] $Action = 'Preview',
    [ValidatePattern('\A[0-9a-fA-F]{64}\z')]
    [string] $ExpectedLauncherSha256
)
$ErrorActionPreference = 'Stop'

function Get-DailyLauncher($user, $local) {
    $policy = $user.OpenSubKey('Software\Microsoft\Windows\CurrentVersion\Policies\System')
    try {
        if (!$policy -or $policy.GetValueKind('Shell') -ne [Microsoft.Win32.RegistryValueKind]::String) {
            throw 'Expected a user Shell policy of type REG_SZ.'
        }
        $command = $policy.GetValue('Shell')
        foreach ($folder in 'LotusShell', 'Lotus') {
            $path = "$local\Programs\$folder\lotus-shell.exe"
            if ($path.Equals($command, [StringComparison]::OrdinalIgnoreCase) -or
                ('"' + $path + '"').Equals($command, [StringComparison]::OrdinalIgnoreCase)) {
                return [pscustomobject]@{ Launcher = $path; Command = $command }
            }
        }
        throw 'Shell policy must select a supported daily Lotus launcher without arguments.'
    } finally { if ($policy) { $policy.Dispose() } }
}

function Assert-PlainItem($path, [bool] $directory) {
    $item = Get-Item -LiteralPath $path -Force
    if ($item.PSIsContainer -ne $directory -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Unexpected item type or redirection at $path"
    }
}

function Assert-DailySetup($local, $launcher) {
    $install = [IO.Path]::GetDirectoryName($launcher)
    $profileRoot = "$local\Lotus\standalone-lab"
    foreach ($directory in $local, "$local\Programs", $install, "$local\Lotus", $profileRoot) {
        Assert-PlainItem $directory $true
    }
    foreach ($file in $launcher, "$install\lotus.exe", "$install\lotus-settings.exe") {
        Assert-PlainItem $file $false
    }

    $entries = (Get-ChildItem -LiteralPath $profileRoot -Force).Name
    foreach ($name in 'starting', 'native-running', 'native-once', 'next-sign-in') {
        if ($entries -contains $name) { throw "Pending or one-use sign-in marker present ($name)." }
    }
    foreach ($name in 'daily-sign-in', 'native-daily') {
        if ($name -eq 'native-daily' -and $entries -notcontains $name) { continue }
        $path = "$profileRoot\$name"
        Assert-PlainItem $path $false
        if ([IO.FileInfo]::new($path).Length -ne [Text.Encoding]::UTF8.GetByteCount($launcher) -or
            !$launcher.Equals([IO.File]::ReadAllText($path), [StringComparison]::Ordinal)) {
            throw "Launcher mismatch in $name."
        }
    }
}

function Test-Delegation($key) {
    if (!$key -or $key.GetValueNames() -notcontains $valueName) { return $false }
    if ($key.GetValueKind($valueName) -ne [Microsoft.Win32.RegistryValueKind]::DWord -or
        $key.GetValue($valueName) -ne 1) {
        throw 'Conflicting Welcome registration. Expected absence or DWORD 1. No overwrite allowed.'
    }
    return $true
}

$local = [Environment]::GetFolderPath('LocalApplicationData')
if ($local -notmatch '^[A-Za-z]:\\') { throw 'Expected a local application data directory.' }
$view = [Microsoft.Win32.RegistryView]::Registry64
$user = [Microsoft.Win32.RegistryKey]::OpenBaseKey('CurrentUser', $view)
try { $selection = Get-DailyLauncher $user $local } finally { $user.Dispose() }
# Failed startup can consume the daily grants. Undo needs only the exact
# selected path and DWORD, never a functioning install or healthy startup.
$launcher = $selection.Launcher
if ($Action -ne 'Undo') { Assert-DailySetup $local $launcher }
if ($Action -eq 'Enable' -and !$ExpectedLauncherSha256) {
    throw 'Enable requires -ExpectedLauncherSha256 from the approved build.'
}
if ($ExpectedLauncherSha256) {
    if ((Get-FileHash -LiteralPath $launcher -Algorithm SHA256).Hash -ne $ExpectedLauncherSha256) {
        throw 'Installed launcher differs from the approved build.'
    }
    'Launcher SHA-256 matches the supplied digest.'
} else { 'Launcher build not checked.' }

$root = 'SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon\ShellPrograms'
$subkey = "$root\$($selection.Command)"
$valueName = 'HandlesShellDesktopSwitchEvent'
"HKLM (64-bit)\$subkey [$valueName]"
$machine = [Microsoft.Win32.RegistryKey]::OpenBaseKey('LocalMachine', $view)
$key = $null
try {
    if ($Action -ne 'Preview') {
        $principal = [Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent())
        if (!$principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
            throw 'Run the requested change as administrator under the same account.'
        }
    }
    $key = $machine.OpenSubKey($subkey, ($Action -ne 'Preview'))
    if ($Action -eq 'Enable' -and !$key) { $key = $machine.CreateSubKey($subkey) }
    $enabled = Test-Delegation $key
    if ($Action -eq 'Preview') {
        if ($enabled) { 'DWORD 1 present. Undo would remove this value only.' }
        else { 'Absent. Enable would set DWORD 1.' }
        return
    }
    if ($enabled -eq ($Action -eq 'Enable')) { 'Already in the requested state.'; return }
    if ($enabled) { $key.DeleteValue($valueName) }
    else { $key.SetValue($valueName, 1, [Microsoft.Win32.RegistryValueKind]::DWord) }
    if ((Test-Delegation $key) -ne ($Action -eq 'Enable')) { throw 'Registration readback failed.' }
    "Verified $Action."
} finally {
    if ($key) { $key.Dispose() }
    $machine.Dispose()
}
