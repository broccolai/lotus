#requires -Version 5.1
# Passive observation only. The label describes the operator's intended action.
[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [ValidateSet('Idle', 'Emoji', 'History', 'Paste', 'Snip')]
    [string]$Trial
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$root = 'C:\LotusLab'
if ([Environment]::MachineName -ne 'LOTUSLAB' -or
    [Security.Principal.WindowsIdentity]::GetCurrent().Name -ne 'LOTUSLAB\Tester' -or
    $env:LOCALAPPDATA -ne [Environment]::GetFolderPath('LocalApplicationData')) {
    throw 'Requires the disposable LOTUSLAB\Tester session.'
}
$marker = Get-Item -LiteralPath "$root\guest-only" -Force
if ($marker.PSIsContainer -or ($marker.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
    ((Get-Item -LiteralPath $root -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
    throw 'Requires the ordinary lab directory and guest-only marker.'
}
if (-not [Environment]::Is64BitProcess -or
    (Get-FileHash "$env:windir\System32\twinui.pcshell.dll").Hash -ne
    '9F86CDEA28FAB3AB287EBC93EA70F4E9BFFFE44095B14FC29E973E48F857C00E' -or
    (Get-FileHash "$env:windir\explorer.exe").Hash -ne
    'D01D48A0FA6FA89FA408B1927EEE1C3793ECF75B13E2C35C4DC2E5FA043AC3D5') {
    throw 'Requires the inspected x64 26H2 images.'
}

Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class InputUiOwner {
    [DllImport("user32.dll")] static extern IntPtr GetShellWindow();
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    public static uint Read() {
        uint pid;
        return GetWindowThreadProcessId(GetShellWindow(), out pid) == 0 ? 0 : pid;
    }
}
"@

function Get-DesktopFault($desktop, $since) {
    # Read named fields only. Paths, report payloads and unrelated events stay private.
    $filter = @{ LogName = 'Application'; ProviderName = 'Application Error'; Id = 1000; StartTime = $since }
    try {
        $events = Get-WinEvent -FilterHashtable $filter -MaxEvents 32 -ErrorAction Stop
    } catch {
        if ($_.FullyQualifiedErrorId -like 'NoMatchingEventsFound*') { return }
        throw
    }
    foreach ($event in $events) {
        $fields = @{}
        foreach ($item in ([xml]$event.ToXml()).Event.EventData.Data) {
            $fields[$item.GetAttribute('Name')] = $item.InnerText
        }
        if ($fields['AppName'] -eq 'lotus-shell.exe' -and [long]$fields['ProcessId'] -eq $desktop.Id -and
            [long]$fields['ProcessCreationTime'] -eq $desktop.StartTime.ToFileTimeUtc()) {
            [ordered]@{ Record = $event.RecordId; Utc = $event.TimeCreated.ToUniversalTime().ToString('o')
                Module = $fields['ModuleName']; Version = $fields['ModuleVersion']
                Exception = $fields['ExceptionCode']; Offset = $fields['FaultingOffset'] }
        }
    }
}

$session = (Get-Process -Id $PID).SessionId
$owner = [InputUiOwner]::Read()
if (!$owner -or (Get-Process -Name explorer -ErrorAction SilentlyContinue)) {
    throw 'Requires a registered Lotus desktop without Explorer.'
}
$desktop = Get-Process -Id $owner
$child = Get-CimInstance Win32_Process -Filter "ProcessId = $owner"
$supervisor = Get-Process -Id $child.ParentProcessId
$docks = @(Get-Process -Name lotus | Where-Object SessionId -eq $session)
if ($desktop.ProcessName -ne 'lotus-shell' -or $desktop.SessionId -ne $session -or
    $child.CommandLine -notmatch '(?:^|\s)--desktop-(?:view|only)(?:\s|$)' -or
    $supervisor.ProcessName -ne 'lotus-shell' -or $supervisor.SessionId -ne $session -or
    $supervisor.StartTime -gt $desktop.StartTime -or $docks.Count -ne 1) {
    throw 'Cannot identify the desktop child, supervisor and unique session dock.'
}
$watched = $desktop, $supervisor, $docks[0]
$identity = foreach ($process in $watched) {
    # Retain handles across exit, even if the supervisor replaces its child immediately.
    $null = $process.Handle
    [ordered]@{ Id = $process.Id; Started = $process.StartTime.ToUniversalTime().ToString('o') }
}
if ([InputUiOwner]::Read() -ne $owner -or ($watched | Where-Object HasExited)) {
    throw 'Shell changed during setup.'
}
$since = Get-Date
[ordered]@{ State = 'Ready'; Trial = $Trial; Utc = $since.ToUniversalTime().ToString('o')
    Desktop = $identity[0]; Supervisor = $identity[1]; Dock = $identity[2]
    ControllerRequested = $child.CommandLine -match '--desktop-view' } | ConvertTo-Json -Compress

$timer = [Diagnostics.Stopwatch]::StartNew()
do {
    Start-Sleep -Milliseconds 100
    $current = [InputUiOwner]::Read()
    $lost = @($watched | Where-Object HasExited)
    if ($current -ne $owner -or $lost.Count) {
        [ordered]@{ State = 'Stop'; ElapsedMs = $timer.ElapsedMilliseconds
            Owner = $current; Exited = @($lost | ForEach-Object { $_.Id }) } | ConvertTo-Json -Compress
        Start-Sleep -Seconds 3
        foreach ($process in $watched) {
            if ($process.HasExited) {
                [ordered]@{ Id = $process.Id; Exit = '0x{0:X8}' -f $process.ExitCode } | ConvertTo-Json -Compress
            }
        }
        $faults = @(Get-DesktopFault $desktop $since)
        [ordered]@{ DesktopFaults = $faults } | ConvertTo-Json -Depth 4 -Compress
        exit 2
    }
} while ($timer.ElapsedMilliseconds -lt 10000)
[ordered]@{ State = 'Survived'; ElapsedMs = $timer.ElapsedMilliseconds } | ConvertTo-Json -Compress
