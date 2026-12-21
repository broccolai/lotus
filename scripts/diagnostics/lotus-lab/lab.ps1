#requires -Version 5.1
# Use only on a disposable LOTUSLAB checkpoint. Run the plan action first.
[CmdletBinding(SupportsShouldProcess)]
param([ValidateSet('plan', 'stage', 'report', 'undo')] [string] $Action = 'plan')

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$root = 'C:\LotusLab'
$launcher = "$root\lotus-shell.exe"
$receipt = "$root\trial.log"
$policy = 'Software\Microsoft\Windows\CurrentVersion\Policies\System'
$stamp = 'yyyy-MM-dd HH:mm:ss.fff'

function Assert-PlainFile($path) {
    $item = Get-Item -LiteralPath $path -Force
    if ($item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Expected an ordinary file at $path"
    }
}

function Assert-Guest {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    if ([Environment]::MachineName -ne 'LOTUSLAB' -or $identity.Name -ne 'LOTUSLAB\Tester' -or
        $PSScriptRoot -ne $root -or ![Environment]::Is64BitProcess -or
        $env:LOCALAPPDATA -ne [Environment]::GetFolderPath('LocalApplicationData')) {
        throw 'Requires LOTUSLAB\Tester, local profile and 64-bit PowerShell in C:\LotusLab.'
    }
    if ((Get-Item -LiteralPath $root).Attributes -band [IO.FileAttributes]::ReparsePoint) {
        throw 'Linked lab directory refused.'
    }
    Assert-PlainFile "$root\guest-only"
    Assert-PlainFile $launcher
    if ($Action -in 'stage','undo' -and !$WhatIfPreference -and
        ![Security.Principal.WindowsPrincipal]::new($identity).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
        throw 'Use an elevated PowerShell as the same Tester account.'
    }
    $identity.User.Value
}

function Get-PolicyState($key) {
    if (!$key -or $key.GetValueNames() -notcontains 'Shell') { return 'absent' }
    if ($key.GetValueKind('Shell') -eq 'String' -and $key.GetValue('Shell') -ceq $launcher) { return 'ours' }
    throw 'Foreign Shell policy. Restore the checkpoint.'
}

# Both --enable-sign-in and --cancel remove all four files, even unrelated ones.
function Get-Permissions {
    foreach ($name in 'daily-sign-in','native-once','starting','next-sign-in') {
        $path = "$env:LOCALAPPDATA\Lotus\standalone-lab\$name"
        if (Test-Path -LiteralPath $path) {
            Assert-PlainFile $path
            if ($name -eq 'next-sign-in' -or [IO.File]::ReadAllText($path) -ne $launcher) {
                throw "Unexpected $name. Restore the checkpoint."
            }
            $name
        }
    }
}

function Write-Receipt($message) {
    $bytes = [Text.Encoding]::UTF8.GetBytes("$(Get-Date -Format $stamp) $message`n")
    $journal.Write($bytes, 0, $bytes.Length)
    $journal.Flush($true)
}

function Read-Receipt {
    $reader = [IO.StreamReader]::new($journal, [Text.Encoding]::UTF8, $true, 1024, $true)
    try { $history = $reader.ReadToEnd() -split '\r?\n' } finally { $reader.Dispose() }
    if ($history[0] -notmatch '^([\d-]+ [\d:.]+) begin (S-[\d-]+) ([A-F0-9]{64})$' -or
        $Matches[2] -ne $sid -or $Matches[3] -ne $hash -or ($history -like '* undone *')) {
        throw 'Invalid, changed or closed trial. Restore the checkpoint.'
    }
    if ($Action -eq 'report' -and !($history -like '* armed')) { throw 'Stage incomplete. Use undo.' }
    $Matches[1]
}

function Invoke-Launcher($argument) {
    $start = [Diagnostics.ProcessStartInfo]::new($launcher, $argument)
    $start.UseShellExecute = $false
    $child = [Diagnostics.Process]::Start($start)
    try {
        if ($argument -eq '--check-native-services') {
            $code = if ($child.WaitForExit(15000)) { $child.ExitCode } else { 'timeout' }
            return [pscustomobject]@{ Id = $child.Id; Exit = $code }
        }
        $child.WaitForExit()
        if ($child.ExitCode -ne 0) { throw "$argument exit=$($child.ExitCode) pid=$($child.Id). See shell.launch." }
    } finally { $child.Dispose() }
}

function Undo-Trial {
    $state = Get-PolicyState $key
    $markers = @(Get-Permissions)
    if ($markers.Count) {
        if ($state -ne 'ours') { throw 'Policy changed with permissions present. Restore checkpoint.' }
        Invoke-Launcher '--cancel'
        if (@(Get-Permissions).Count) { throw 'Permissions remain. Restore checkpoint.' }
    }
    if ($state -eq 'ours') {
        if ((Get-PolicyState $key) -ne 'ours') { throw 'Policy changed during undo.' }
        $key.DeleteValue('Shell')
    }
    if ((Get-PolicyState $key) -ne 'absent') { throw 'Shell removal failed.' }
    Write-Receipt "undone policy=$state cleared=$($markers -join ',')"
    'UNDO verified. No permissions or HKCU Shell. Current desktop unchanged.'
}

function Start-Trial {
    if ((Get-PolicyState $key) -ne 'absent' -or @(Get-Permissions).Count) {
        throw 'Stage needs an unused Explorer checkpoint.'
    }
    Write-Receipt "begin $sid $hash"
    $key.SetValue('Shell', $launcher, [Microsoft.Win32.RegistryValueKind]::String)
    # No launcher has run yet. A new permission here belongs to another writer.
    if ((Get-PolicyState $key) -ne 'ours') { throw 'Policy changed during stage.' }
    try {
        if (@(Get-Permissions).Count) { throw 'Permissions appeared during stage.' }
    } catch {
        if ((Get-PolicyState $key) -eq 'ours') { $key.DeleteValue('Shell') }
        throw
    }
    try {
        Invoke-Launcher '--enable-sign-in'
        if ((@(Get-Permissions) -join ',') -ne 'daily-sign-in') { throw 'Daily permission missing.' }
        Invoke-Launcher '--try-native-once'
        if ((@(Get-Permissions) -join ',') -ne 'daily-sign-in,native-once' -or
            (Get-PolicyState $key) -ne 'ours') { throw 'Trial was not armed.' }
        Write-Receipt 'armed'
    } catch {
        $reason = $_.Exception.Message
        try { Undo-Trial } catch { throw "$reason Rollback incomplete. $_" }
        throw "$reason Rolled back. Restore checkpoint before retry."
    }
    'ARMED daily + native once. Sign out manually, then sign in and run report.'
}

# Lotus writes a header, details and a blank line. Ignore continuation text,
# unrelated contexts and old sessions, including across one log rotation.
function Read-TrialEvents($since) {
    foreach ($file in 'lotus.previous.log','lotus.log') {
        $path = "$env:LOCALAPPDATA\Lotus\logs\$file"
        if (!(Test-Path -LiteralPath $path -PathType Leaf)) { continue }
        $share = [IO.FileShare]::ReadWrite -bor [IO.FileShare]::Delete
        $stream = [IO.File]::Open($path, 'Open', 'Read', $share)
        $reader = [IO.StreamReader]::new($stream)
        try { $lines = $reader.ReadToEnd() -split '\r?\n' } finally { $reader.Dispose() }
        ConvertFrom-LotusLog $lines $since
    }
}

function ConvertFrom-LotusLog($lines, $since) {
    $header = '^\[([\d-]+ [\d:.]+)\] version=\S+ pid=(\d+) severity=(\w+) context=shell\.(native_trial|material|dock|dock_readiness|recovery|launch) dropped_writes=(\d+)$'
    for ($i = 0; $i + 1 -lt $lines.Length; $i++) {
        if ($lines[$i] -match $header -and $Matches[1] -ge $since) {
            [pscustomobject]@{
                Time = $Matches[1]; Id = [int]$Matches[2]; Level = $Matches[3]
                Area = $Matches[4]; Dropped = [int]$Matches[5]; Detail = $lines[$i+1]
            }
        }
    }
}

function Show-WindowsEvents($since) {
    $filter = @{ LogName = 'Application','System'; Id = 26,1000,1002
        StartTime = [datetime]::ParseExact($since, $stamp, $null) }
    try {
        $events = @(Get-WinEvent -FilterHashtable $filter | Where-Object {
            $_.ProviderName -in 'Microsoft-Windows-Winlogon','Application Popup','Application Error','Application Hang' -and
            $_.ToXml() -match '(?<![\w.-])lotus(-shell)?\.exe(?![\w.-])'
        } | ForEach-Object { "$($_.ProviderName)/$($_.Id)" })
        "Windows events=$($events.Count) $($events | Select-Object -First 1)"
    } catch {
        if ($_.FullyQualifiedErrorId -like 'NoMatchingEventsFound,*') { 'Windows events=0' }
        else { 'Windows events unavailable' }
    }
}

function Show-Report($since) {
    $markers = @(Get-Permissions) -join ','
    $state = Get-PolicyState $key
    "LOTUSLAB since $since  Shell=$state  $markers"
    Show-WindowsEvents $since
    $events = @(Read-TrialEvents $since)
    $starts = @($events | Where-Object { $_.Area -eq 'material' -and $_.Detail -like 'phase=before-desktop *' })
    $issues = @($events | Where-Object {
        $_.Level -eq 'error' -and !($_.Area -eq 'dock' -and $_.Detail -match '^Started PID \d+$')
    })
    "Log events=$($events.Count) sessions=$($starts.Count) errors=$($issues.Count) dropped=$(@($events | Where-Object Dropped -gt 0).Count -gt 0)"
    foreach ($issue in ($issues | Select-Object -Last 3)) {
        $hr = [regex]::Match($issue.Detail, '0x[\da-fA-F]{8}').Value
        "  $($issue.Time.Substring(11)) pid=$($issue.Id) $($issue.Area) $hr"
    }
    if ($starts.Count -ne 1) { return 'CHECK skipped. Expected one logged sign-in since stage.' }
    $owner = $starts[0].Id
    $session = @($events | Where-Object Id -eq $owner)
    $trial = @($session | Where-Object Area -eq 'native_trial' | ForEach-Object Detail)
    $material = @($session | Where-Object Area -eq 'material' | ForEach-Object Detail)
    $dockReady = [bool]($material -like 'phase=dock-ready *')
    $used = $trial -contains 'Consumed one-sign-in request'
    $provider = $trial -contains 'Windows service provider created'
    $started = $trial -contains 'Controller Start returned success'
    $ended = ($trial -contains 'Controller stopped') -or ($trial -like 'Controller failed:*')
    $created = @($trial -like 'Created *' | ForEach-Object { $_.Substring(8) })
    $baseline = ($created -join ',') -eq 'window messages,monitor manager,settings cache,windowing environment,monitor notifications,acrylic policy'
    "Supervisor=$owner dock-ready=$dockReady consumed=$used provider=$provider"
    "Created=$($created.Count) six-in-order=$baseline Start=$started ended=$ended"
    "Last component: $($trial -match '^Creat(ing|ed) ' | Select-Object -Last 1)"
    $lastSample = $material -like 'phase=*' | Select-Object -Last 1
    if ($lastSample -match '^phase=(\S+) elapsed_ms=(\d+) policy=(\S+) shell_window=\w+ competing=(\w+)$') {
        "Sample $($Matches[1]) $($Matches[2])ms policy=$($Matches[3]) competing=$($Matches[4])"
    }
    $live = Get-Process -Id $owner -ErrorAction SilentlyContinue
    if (!$live -or $live.Path -ne $launcher -or $live.SessionId -ne [Diagnostics.Process]::GetCurrentProcess().SessionId -or
        $live.StartTime.ToString($stamp) -lt $since -or $live.StartTime.ToString($stamp) -gt $starts[0].Time -or
        !$used -or !$started -or $ended -or
        $state -ne 'ours' -or $markers -ne 'daily-sign-in') {
        return 'CHECK skipped. No confirmed active trial.'
    }
    # The supervisor starts a separate automatic probe. Require this PID and time.
    $now = Get-Date -Format $stamp
    $check = Invoke-Launcher '--check-native-services'
    "CHECK pid=$($check.Id) exit=$($check.Exit)"
    Read-TrialEvents $now | Where-Object Id -eq $check.Id | ForEach-Object {
        if ($_.Detail -match '^(External monitor service count=\d+, Win32 count=\d+|Microsoft capture items ready=\d+/\d+)$') {
            $_.Detail
        } elseif ($_.Level -eq 'error') {
            "  $($_.Area) $([regex]::Match($_.Detail, '0x[\da-fA-F]{8}').Value)"
        }
    }
}

function Invoke-Lab {
    $sid = Assert-Guest
    $hash = (Get-FileHash -LiteralPath $launcher -Algorithm SHA256).Hash
    $key = $null
    $journal = $null
    try {
        if ($Action -in 'plan','stage') {
            $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($policy)
            Assert-PlainFile "$root\lotus.exe"
            Assert-PlainFile "$root\lotus-settings.exe"
            if ((Test-Path -LiteralPath $receipt) -or (Get-PolicyState $key) -ne 'absent' -or @(Get-Permissions).Count) {
                throw 'Already used or configured. Restore the clean checkpoint.'
            }
            if ($Action -eq 'plan') {
                return 'PLAN only. Stage sets HKCU Shell, then --enable-sign-in and --try-native-once.'
            }
        } else {
            Assert-PlainFile $receipt
        }
        if (!$PSCmdlet.ShouldProcess('LOTUSLAB\Tester', $Action)) { return }
        if ($key) { $key.Dispose() }
        if ($Action -eq 'stage') {
            # CreateNew wins the single-use claim before any policy mutation.
            $journal = [IO.File]::Open($receipt, 'CreateNew', 'ReadWrite', 'None')
            $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey($policy)
            Start-Trial
            return
        }
        if ($Action -eq 'report') {
            $journal = [IO.File]::Open($receipt, 'Open', 'Read', 'Read')
            $since = Read-Receipt
            $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($policy)
            Show-Report $since
        } else {
            $journal = [IO.File]::Open($receipt, 'Open', 'ReadWrite', 'None')
            $null = Read-Receipt
            $journal.Position = $journal.Length
            $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($policy, $true)
            Undo-Trial
        }
    } finally {
        if ($journal) { $journal.Dispose() }
        if ($key) { $key.Dispose() }
    }
}

try { Invoke-Lab }
catch { Write-Host "STOP $($_.Exception.Message)"; exit 1 }
