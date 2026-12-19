#requires -Version 5.1
# Read-only snapshot. Marker presence does not validate sign-in permission.
$ErrorActionPreference = 'Stop'
$currentVersion = 'HKCU:\Software\Microsoft\Windows\CurrentVersion'

function Read-StartupValue($key, $name) {
    try {
        $value = (Get-ItemProperty -LiteralPath "$currentVersion\$key").$name
        if ([string]::IsNullOrWhiteSpace($value)) { return 'absent' }
        switch ($name) {
            'Shell' { [IO.Path]::GetFileName($value.Trim().Trim('"')) -eq 'lotus-shell.exe' }
            'PreviousFailure_SourceFile' { [IO.Path]::GetFileName($value) }
            'PreviousFailure_SourceLine' { [int]$value }
            'PreviousFailure_Result' { '0x{0:X8}' -f ([long]$value -band 4294967295L) }
        }
    } catch [System.Management.Automation.ItemNotFoundException] {
        'absent'
    } catch { 'unavailable' }
}

# Report a choice, never infer a successful next boot. Compare paths locally
# without emitting them. Do not read through a redirected marker.
function Get-StartupSelection {
    try {
        $value = (Get-ItemProperty -LiteralPath "$currentVersion\Policies\System" -Name Shell).Shell
        $launcher = $value.Trim()
        if ($launcher -match '^"([^"]+)"$') { $launcher = $Matches[1] }
        if ($launcher -notmatch '^[A-Za-z]:\\[^"]*\\lotus-shell\.exe$') { return 'Other shell or unrecognized path' }
        $root = Join-Path $env:LOCALAPPDATA 'Lotus\standalone-lab'
        $present = @{}
        foreach ($name in 'daily-sign-in','starting','native-daily','native-running','native-once','next-sign-in') {
            $path = Join-Path $root $name
            if (!(Test-Path -LiteralPath $path)) { continue }
            $file = Get-Item -LiteralPath $path -Force
            if ($file.PSIsContainer -or ($file.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
                $file.Length -gt 131072 -or [IO.File]::ReadAllText($path) -cne $launcher) {
                return 'Unverified marker or launcher mismatch'
            }
            $present[$name] = $true
        }
        if ($present.starting -or $present.'native-running') { return 'Unconfirmed startup attempt' }
        if ($present.'daily-sign-in') {
            if ($present.'native-once') { return 'One-use native trial' }
            if ($present.'native-daily') { return 'Recurring native requested' }
            return 'Ordinary Lotus requested'
        }
        if ($present.'next-sign-in') { return 'One-use request (age unverified)' }
        return 'No Lotus request'
    } catch { return 'Unavailable' }
}

function Get-LastNativeOutcome {
    $messages = @{
        pending = 'Started, no final result recorded'
        interrupted = 'Previous startup was interrupted'
        verification = 'Build or service verification failed'
        confirmed = 'Confirmed during a healthy session'
        'ordinary-requested' = 'Ordinary setup replaced the native selection'
        cancelled = 'Cancelled'
        replacement = 'Desktop replaced before confirmation'
        controller = 'Native desktop or controller stopped'
        'ownership-or-dock' = 'Lost shell ownership or dock readiness'
        'service-check' = 'Native service check failed'
        shutdown = 'Clean controller shutdown unconfirmed'
        'incomplete-check' = 'Service check incomplete at shutdown'
    }
    try {
        $path = Join-Path $env:LOCALAPPDATA 'Lotus\standalone-lab\native-outcome'
        if (!(Test-Path -LiteralPath $path)) { return 'No record' }
        $file = Get-Item -LiteralPath $path -Force
        if (!$file.PSIsContainer -and !($file.Attributes -band [IO.FileAttributes]::ReparsePoint) -and $file.Length -le 64) {
            $reason = [IO.File]::ReadAllText($path)
            if ($messages.ContainsKey($reason)) { return $messages[$reason] }
        }
    } catch { return 'Unavailable' }
    return 'Unknown record'
}

$now = Get-Date
function Read-LatestShellEvent($log, $provider, $id) {
    # Classic Winlogon events can be in Application despite provider metadata.
    $filter = @{ LogName = $log; Id = $id; StartTime = $now.AddHours(-24); EndTime = $now }
    try {
        $event = Get-WinEvent -FilterHashtable $filter | Where-Object {
            $_.ProviderName -eq $provider -and $_.ToXml() -match '(?<![\w.-])lotus-shell\.exe(?![\w.-])'
        } | Select-Object -First 1
        if ($event) { return $event.TimeCreated.ToString('yyyy-MM-dd HH:mm:ss zzz') }
        'none'
    } catch {
        if ($_.FullyQualifiedErrorId -like 'NoMatchingEventsFound,*') { return 'none' }
        'unavailable'
    }
}

try {
    $processes = Get-Process | Where-Object { $_.ProcessName -in 'lotus', 'lotus-shell', 'lotus-settings', 'explorer' }
    foreach ($name in 'lotus', 'lotus-shell', 'lotus-settings', 'explorer') {
        $ids = ($processes | Where-Object ProcessName -eq $name).Id -join ', '
        if (!$ids) { $ids = 'none' }
        "$name PIDs = $ids"
    }
} catch { 'Process IDs unavailable' }

foreach ($marker in 'daily-sign-in', 'starting', 'native-once', 'native-daily', 'native-running', 'next-sign-in') {
    try {
        $path = Join-Path $env:LOCALAPPDATA "Lotus\standalone-lab\$marker"
        "$marker = $(Test-Path -LiteralPath $path -PathType Leaf)"
    } catch { "$marker = unavailable" }
}
"Shell policy names lotus-shell.exe = $(Read-StartupValue 'Policies\System' 'Shell')"

try {
    $observation = & (Join-Path $PSScriptRoot 'observe-desktop-shell.ps1') -Seconds 0
    "Current desktop owner = $($observation.DesktopOwner) (PID $($observation.ShellProcessId))"
} catch { 'Current desktop owner = unavailable' }
"Next sign-in selection = $(Get-StartupSelection)"
"Last recurring native outcome = $(Get-LastNativeOutcome)"

'Latest events naming lotus-shell.exe (last 24 hours)'
"Winlogon 1002 = $(Read-LatestShellEvent @('Application', 'System') 'Microsoft-Windows-Winlogon' 1002)"
"Application Popup 26 = $(Read-LatestShellEvent 'System' 'Application Popup' 26)"

'Windows ImmersiveShell Startup (shared, undated, cannot identify the failing process)'
foreach ($field in 'PreviousFailure_SourceFile', 'PreviousFailure_SourceLine', 'PreviousFailure_Result') {
    "$field = $(Read-StartupValue 'ImmersiveShell\Startup' $field)"
}
