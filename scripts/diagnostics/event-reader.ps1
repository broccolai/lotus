# Incremental UTF-8 log observation. Keep incomplete lines until the next poll,
# share the file with its writer, and reopen after truncation or replacement.
function Close-EventReader {
    param([hashtable] $State)

    if ($State.Reader) { $State.Reader.Dispose() }
    $State.Reader = $null
    $State.Pending = ""
    $State.Discarding = $false
}

function Read-NewEvents {
    param([string] $Path, [hashtable] $State)

    try { $file = Get-Item -LiteralPath $Path -ErrorAction Stop }
    catch {
        Close-EventReader $State
        return
    }
    if ($file.PSIsContainer) {
        Close-EventReader $State
        return
    }
    $probe = $null
    try {
        $probe = [System.IO.File]::Open(
            $file.FullName, [System.IO.FileMode]::Open, [System.IO.FileAccess]::Read,
            [System.IO.FileShare]::ReadWrite -bor [System.IO.FileShare]::Delete
        )
        $prefix = [byte[]]::new(64)
        $length = $probe.Read($prefix, 0, $prefix.Length)
        $prefix = [Convert]::ToHexString($prefix, 0, $length)
    } catch {
        Close-EventReader $State
        Write-Verbose "Event log could not be observed: $_"
        return
    } finally {
        if ($probe) { $probe.Dispose() }
    }
    if ($State.Reader -and (
        $State.Path -ne $file.FullName -or
        ($IsWindows -and $State.Created -ne $file.CreationTimeUtc) -or
        -not $prefix.StartsWith($State.Prefix, [StringComparison]::Ordinal) -or
        $file.Length -lt $State.Reader.BaseStream.Position
    )) {
        Close-EventReader $State
    }
    $State.Prefix = $prefix
    if (-not $State.Reader) {
        $stream = $null
        try {
            $stream = [System.IO.File]::Open(
                $file.FullName, [System.IO.FileMode]::Open, [System.IO.FileAccess]::Read,
                [System.IO.FileShare]::ReadWrite -bor [System.IO.FileShare]::Delete
            )
            $State.Reader = [System.IO.StreamReader]::new($stream, [System.Text.Encoding]::UTF8, $true)
            $State.Path = $file.FullName
            $State.Created = $file.CreationTimeUtc
        } catch {
            if ($stream) { $stream.Dispose() }
            Write-Verbose "Event log could not be opened: $_"
            return
        }
    }

    # Bound work per poll and retained memory even for a malformed endless line.
    $buffer = [char[]]::new(65536)
    try { $count = $State.Reader.Read($buffer, 0, $buffer.Length) }
    catch {
        Close-EventReader $State
        Write-Verbose "Event log could not be read: $_"
        return
    }
    if ($count -eq 0) { return }
    $parts = [string]::new($buffer, 0, $count).Split("`n")
    for ($index = 0; $index -lt $parts.Length; $index++) {
        if (-not $State.Discarding) {
            if ($State.Pending.Length + $parts[$index].Length -gt $buffer.Length) {
                $State.Pending = ""
                $State.Discarding = $true
                "[capture skipped an event exceeding 65536 characters]"
            } else {
                $State.Pending += $parts[$index]
            }
        }
        if ($index -lt $parts.Length - 1) {
            if (-not $State.Discarding -and $State.Pending.Length -gt 0) {
                $State.Pending.TrimEnd("`r")
            }
            $State.Pending = ""
            $State.Discarding = $false
        }
    }
}
