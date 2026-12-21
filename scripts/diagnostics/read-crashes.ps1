#requires -Version 5.1
# Local summary only. No raw log messages, process arguments, titles or dump contents.
[CmdletBinding()]
param()
$ErrorActionPreference = 'Stop'
$lotus = Join-Path $env:LOCALAPPDATA Lotus
# Treat even the dedicated text files as untrusted. Only display complete records
# using the known schema, including fixed event names and numeric fields.
$stampPattern = '[0-9]{4}-[0-9]{2}-[0-9]{2} [0-9]{2}:[0-9]{2}:[0-9]{2}\.[0-9]{3}'
$versionPattern = '(?:unknown|[0-9]+\.[0-9]+\.[0-9]+(?:[-+][0-9A-Za-z.+-]+)?)'
$timeline = "^$stampPattern observer=$versionPattern observer_pid=[0-9]+ " +
    "role=(?:Supervisor|DesktopView|DesktopOnly|Dock) version=$versionPattern pid=[0-9]+ " +
    'stage=(?:Capture|Starting|Supervised|Running|Recovery|Replacing|Replaced|Stopping|Timeout) elapsed_ms=[0-9]+ ' +
    'event=(?:CaptureStarted|CaptureUnavailable|Unhandled code=0x[A-F0-9]{8} tid=[0-9]+ slot=[0-3](?: fast_fail=[0-9]+)?|' +
    'Started|SpawnFailed win32=-?[0-9]+|Ready(?: desktop_tid=[0-9]+)?|Timeout missed_probes=[0-9]+|' +
    'RecoveryUnavailable|(?:Retry|RetriesExhausted) consecutive=[0-9]+|' +
    'Exit code=0x[A-F0-9]{8}(?: lifetime_ms=[0-9]+ cpu_ms=[0-9]+)?)$'

function Read-History {
    foreach ($file in 'timeline.previous.txt','timeline.txt') {
        $path = Join-Path $lotus "crashes\$file"
        if (!(Test-Path -LiteralPath $path -PathType Leaf)) { continue }
        foreach ($line in (Get-Content -LiteralPath $path -Encoding UTF8)) {
            if ($line.Length -le 512 -and $line -cmatch $timeline) {
                if ($line.Contains('Exit code=0xC0000409')) {
                    "$line (fail-fast status, cause unknown)"
                } else {
                    $line
                }
            }
        }
    }

    # The numeric support copy of a successful timeline write ends in local_report=1.
    # Only unmarked fallback and older exit records match the state pattern below.
    $previous = $null
    foreach ($file in 'lotus.previous.log','lotus.log') {
        $path = Join-Path $lotus "logs\$file"
        if (!(Test-Path -LiteralPath $path -PathType Leaf)) { continue }
        $header = $null
        foreach ($line in (Get-Content -LiteralPath $path -Encoding UTF8)) {
            if ($line -cmatch '^\[([0-9. :-]+)\] version=([0-9A-Za-z.+-]+) pid=(\d+) severity=(state|diagnostic|panic) context=([a-z_.]+) dropped_writes=\d+$') {
                $header = $Matches
                if ($header[4] -eq 'panic') {
                    "$($header[1]) panic process=$($header[3]) version=$($header[2])"
                }
                continue
            }
            if (!$header) { continue }
            $stamp = $header[1]
            $observer = $header[2]
            $context = $header[5]
            $observerPid = $header[3]
            $header = $null
            $prior = $previous
            $previous = $null
            if ($context -eq 'shell.desktop_view') {
                if ($line -ceq 'Replacement desktop ready') {
                    "$stamp replacement desktop ready"
                } elseif ($line -cmatch '^Desktop child exited pid=(\d+) stage=([a-z-]+) code=(0x[A-F0-9]{8}) lifetime_ms=(\d+)$' -and $Matches[3] -ne '0x00000000') {
                    if (!$prior -or $prior.Observer -ne "$observer $observerPid" -or
                        $prior.Code -ne $Matches[3] -or
                        [math]::Abs([double]$Matches[4] - $prior.Lifetime) -gt 50) {
                        "$stamp desktop/$($Matches[2]) version=$observer code=$($Matches[3]) lifetime_ms=$($Matches[4])"
                    }
                }
            } elseif ($context.StartsWith('shell.exit.') -and
                $line -cmatch '^@state exit_code=(\d{1,10}) lifetime_ms=(\d+)(?: major=(\d+) minor=(\d+) patch=(\d+)(?: prerelease=(\d+))?)?$') {
                $code = '0x{0:X8}' -f [long]$Matches[1]
                $version = 'unknown'
                if ($Matches[3]) {
                    $version = "$($Matches[3]).$($Matches[4]).$($Matches[5])"
                    if ($Matches[6]) { $version += "-pre.$($Matches[6])" }
                }
                $lifetime = [double]$Matches[2]
                "$stamp $($context.Substring(11)) version=$version observer=$observer code=$code lifetime_ms=$($Matches[2])"
                if ($context -cmatch '^shell\.exit\.(?:desktop|replacement[a-z_]*)$') {
                    $previous = @{Observer="$observer $observerPid"; Code=$code; Lifetime=$lifetime}
                }
            }
        }
    }
    foreach ($name in 'lotus-shell.exe','lotus.exe','lotus-settings.exe','monitor','stacks') {
        $folder = Join-Path $lotus "crashes\$name"
        if (Test-Path -LiteralPath $folder -PathType Container) {
            Get-ChildItem -LiteralPath $folder -Filter '*.dmp' -File |
                Sort-Object LastWriteTime -Descending | Select-Object -First 3 | ForEach-Object {
                    "$($_.LastWriteTime.ToString('yyyy-MM-dd HH:mm:ss')) $name dump bytes=$($_.Length)"
                }
        }
    }
}

# Preserve file order for events within the same millisecond on PowerShell 5.1.
$rows = @(Read-History)
if ($rows.Count) {
    0..($rows.Count - 1) | Sort-Object { $rows[$_].Substring(0, [Math]::Min(23, $rows[$_].Length)) }, { $_ } |
        ForEach-Object { $rows[$_] }
}
