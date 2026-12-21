#requires -Version 5.1
# Local summary only. No raw log messages, process arguments, titles or dump contents.
[CmdletBinding()]
param()
$ErrorActionPreference = 'Stop'
$lotus = Join-Path $env:LOCALAPPDATA Lotus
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
        $header = $null
        if ($context -eq 'shell.desktop_view') {
            if ($line -ceq 'Replacement desktop ready') {
                "$stamp replacement desktop ready"
            } elseif ($line -cmatch '^Desktop child exited pid=(\d+) stage=([a-z-]+) code=(0x[A-F0-9]{8}) lifetime_ms=(\d+)$' -and $Matches[3] -ne '0x00000000') {
                if ($previous -ne "$observer $($Matches[3]) $($Matches[4])") {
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
            "$stamp $($context.Substring(11)) version=$version observer=$observer code=$code lifetime_ms=$($Matches[2])"
            $previous = "$observer $code $($Matches[2])"
        }
    }
}
foreach ($name in 'lotus-shell.exe','lotus.exe','lotus-settings.exe','monitor') {
    $folder = Join-Path $lotus "crashes\$name"
    if (Test-Path -LiteralPath $folder -PathType Container) {
        Get-ChildItem -LiteralPath $folder -Filter '*.dmp' -File |
            Sort-Object LastWriteTime -Descending | Select-Object -First 3 | ForEach-Object {
                "$($_.LastWriteTime.ToString('yyyy-MM-dd HH:mm:ss')) $name dump bytes=$($_.Length)"
            }
    }
}
