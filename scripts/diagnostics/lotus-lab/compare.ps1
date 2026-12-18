[CmdletBinding()]
param(
    [Parameter(Mandatory = $true, Position = 0)] [string] $Baseline,
    [Parameter(Mandatory = $true, Position = 1)] [string] $Guest
)

# Read only the report's fixed summary lines. Never echo report text or paths.
function Read-Report([string] $Path) {
    $result = [ordered]@{ markers='unknown'; sessions='unknown'; errors='unknown'; dropped='unknown'; windows='unknown'; dock='unknown'; consumed='unknown'; provider='unknown'; created='unknown'; six='unknown'; start='unknown'; ended='unknown'; last='unknown'; check='unknown'; monitor='unknown'; capture='unknown' }
    $valid = $true
    try { $lines = @([IO.File]::ReadAllLines((Resolve-Path -LiteralPath $Path -ErrorAction Stop).ProviderPath)) }
    catch { return [pscustomobject]@{ Fields=$result; Valid=$false } }
    function One([string] $Pattern) {
        $found = @($lines | Where-Object { $_ -cmatch $Pattern })
        if ($found.Count -ne 1) { return $null }
        return [regex]::Match($found[0], $Pattern)
    }
    $m = One '^LOTUSLAB since \d{4}-\d\d-\d\d \d\d:\d\d:\d\d\.\d{3}  Shell=(\w+)  (.*)$'
    if ($m) {
        $marker = $m.Groups[2].Value
        if ($marker -eq '') { $result.markers = 'none' }
        elseif ($marker -cmatch '^(daily-sign-in|native-once|starting|next-sign-in)(,(daily-sign-in|native-once|starting|next-sign-in))*$' -and @($marker -split ',' | Select-Object -Unique).Count -eq @($marker -split ',').Count) { $result.markers = $marker }
        else { $valid = $false }
        if ($m.Groups[1].Value -cne 'ours') { $valid = $false }
    } else { $valid = $false }
    $m = One '^Windows events=(\d+)(?: [^\r\n]*)?$'
    if ($m) { $result.windows = $m.Groups[1].Value } else { $valid = $false }
    $m = One '^Log events=(\d+) sessions=(\d+) errors=(\d+) dropped=(True|False)$'
    if ($m) { $result.sessions=$m.Groups[2].Value; $result.errors=$m.Groups[3].Value; $result.dropped=$m.Groups[4].Value } else { $valid=$false }
    $m = One '^Supervisor=\d+ dock-ready=(True|False) consumed=(True|False) provider=(True|False)$'
    if ($m) { $result.dock=$m.Groups[1].Value; $result.consumed=$m.Groups[2].Value; $result.provider=$m.Groups[3].Value } else { $valid=$false }
    $m = One '^Created=(\d+) six-in-order=(True|False) Start=(True|False) ended=(True|False)$'
    if ($m) { $result.created=$m.Groups[1].Value; $result.six=$m.Groups[2].Value; $result.start=$m.Groups[3].Value; $result.ended=$m.Groups[4].Value } else { $valid=$false }
    $m = One '^Last component: (Creating|Created) ([a-z][a-z -]{0,60})$'
    if ($m) {
        $name = $m.Groups[2].Value
        if ($name -notin @('window messages','monitor manager','settings cache','windowing environment','monitor notifications','acrylic policy','immersive shell broker host','shell notifier','notification manager','session idle detector','touch keyboard experience')) { $name = 'other' }
        $result.last = "$($m.Groups[1].Value) $name"
    } else { $valid=$false }
    $m = One '^CHECK pid=\d+ exit=(-?\d+)$'
    if ($m) { $result.check=$m.Groups[1].Value } else { $valid=$false }
    $m = One '^External monitor service count=(\d+), Win32 count=(\d+)$'
    if ($m) { $result.monitor="$($m.Groups[1].Value)/$($m.Groups[2].Value)" } else { $valid=$false }
    $m = One '^Microsoft capture items ready=(\d+)/(\d+)$'
    if ($m) { $result.capture="$($m.Groups[1].Value)/$($m.Groups[2].Value)" } else { $valid=$false }
    foreach ($prefix in @('LOTUSLAB ', 'Windows events', 'Log events=', 'Supervisor=', 'Created=', 'Last component:', 'CHECK ', 'External monitor service count=', 'Microsoft capture items ready=')) {
        if (@($lines | Where-Object { $_.StartsWith($prefix, [StringComparison]::Ordinal) }).Count -ne 1) { $valid=$false }
    }
    if (@($lines | Where-Object { $_ -cmatch '^  [a-z_]+ (?:0x[\da-fA-F]{8})?$' }).Count -ne 0) { $valid=$false }
    if ($result.sessions -cne '1' -or $result.errors -cne '0' -or $result.dropped -cne 'False' -or $result.windows -cne '0' -or $result.check -cne '0' -or $result.dock -cne 'True' -or $result.consumed -cne 'True' -or $result.provider -cne 'True' -or $result.start -cne 'True' -or $result.ended -cne 'False' -or $result.markers -cne 'daily-sign-in') { $valid=$false }
    [pscustomobject]@{ Fields=$result; Valid=$valid }
}

$a = Read-Report $Baseline
$b = Read-Report $Guest
if ($a.Fields.created -cne '6' -or $a.Fields.six -cne 'True' -or $b.Fields.created -cne '7' -or $b.Fields.six -cne 'False') { $a.Valid=$false; $b.Valid=$false }
'Field | baseline | guest'
foreach ($key in $a.Fields.Keys) { '{0} | {1} | {2}' -f $key, $a.Fields[$key], $b.Fields[$key] }
if ($a.Valid -and $b.Valid) { 'Comparison: complete observations' } else { 'Comparison: indeterminate' }
