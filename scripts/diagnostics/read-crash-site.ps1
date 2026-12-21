#requires -Version 5.1
# Explicit local inspection only. Never load a module or follow a path from the dump.
[CmdletBinding()]
param([Parameter(Mandatory)][ValidateRange(1,3)][int] $Slot)
$ErrorActionPreference = 'Stop'
$path = Join-Path $env:LOCALAPPDATA "Lotus\crashes\stacks\child-$Slot.dmp"
$reader = [IO.BinaryReader]::new([IO.File]::OpenRead($path))
function Read-U32([long] $At) {
    $reader.BaseStream.Position = $At
    $reader.ReadUInt32()
}
function Read-U64([long] $At) {
    $reader.BaseStream.Position = $At
    $reader.ReadUInt64()
}
try {
    # MINIDUMP_HEADER and 12-byte MINIDUMP_DIRECTORY entries.
    if ((Read-U32 0) -ne 0x504D444D) { throw 'Invalid minidump signature' }
    $count = Read-U32 8
    [long] $directory = Read-U32 12
    if ($count -gt 256) { throw 'Invalid stream count' }
    $streams = @{}
    for ($i = 0; $i -lt $count; $i++) {
        $entry = $directory + 12 * $i
        $streams[[int](Read-U32 $entry)] = [long](Read-U32 ($entry + 8))
    }
    if (!$streams[6] -or !$streams[4]) { throw 'Missing exception or module stream' }
    $exception = $streams[6]
    $address = Read-U64 ($exception + 24)
    $code = '0x{0:X8}' -f (Read-U32 ($exception + 8))
    $result = [ordered]@{
        Exception = $code
        Thread = Read-U32 $exception
        FastFail = $null
        Module = 'unknown'
        RVA = $null
        PdbGuid = $null
        PdbAge = $null
    }
    if ($code -eq '0xC0000409' -and (Read-U32 ($exception + 32)) -gt 0) {
        $result.FastFail = Read-U64 ($exception + 40)
    }
    # MINIDUMP_MODULE uses four-byte packing, including on x64.
    $modules = $streams[4]
    $count = Read-U32 $modules
    if ($count -gt 16384) { throw 'Invalid module count' }
    for ($i = 0; $i -lt $count; $i++) {
        $entry = $modules + 4 + 108 * $i
        $base = Read-U64 $entry
        if ($address -lt $base -or ($address - $base) -ge (Read-U32 ($entry + 8))) { continue }
        $result.RVA = '0x{0:X}' -f ($address - $base)
        $name = Read-U32 ($entry + 20)
        $length = Read-U32 $name
        if ($length -le 65536 -and $length % 2 -eq 0) {
            $image = [Text.Encoding]::Unicode.GetString($reader.ReadBytes($length))
            if ($image -cmatch '(?:^|[\\/])([a-zA-Z0-9._-]{1,128})\z') { $result.Module = $Matches[1] }
        }
        $size = Read-U32 ($entry + 76)
        [long] $cv = Read-U32 ($entry + 80)
        if ($size -ge 24 -and (Read-U32 $cv) -eq 0x53445352) {
            $result.PdbGuid = [guid]::new($reader.ReadBytes(16))
            $result.PdbAge = Read-U32 ($cv + 20)
        }
        break
    }
    [pscustomobject]$result
} finally {
    $reader.Dispose()
}
