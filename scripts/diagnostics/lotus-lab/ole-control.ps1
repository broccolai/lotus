#requires -Version 5.1
# Disposable LOTUSLAB guest only. This replaces the guest clipboard.
param([int] $ChildOf = 0)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

function Assert-Guest {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    if ([Environment]::MachineName -cne 'LOTUSLAB' -or $identity.Name -cne 'LOTUSLAB\Tester') {
        throw 'Requires LOTUSLAB\Tester.'
    }
    $root = Get-Item -LiteralPath 'C:\LotusLab' -Force
    if (!$root.PSIsContainer -or ($root.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw 'Expected an unlinked lab directory.'
    }
    $marker = Get-Item -LiteralPath 'C:\LotusLab\guest-only' -Force
    if ($marker.PSIsContainer -or ($marker.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw 'Expected an ordinary guest-only marker.'
    }
}

Assert-Guest
if ($PSVersionTable.PSEdition -ne 'Desktop' -or $PSVersionTable.PSVersion.Major -ne 5 -or
    $PSVersionTable.PSVersion.Minor -ne 1 -or [IO.Path]::GetFileName((Get-Process -Id $PID).Path) -ine 'powershell.exe') {
    throw 'Requires Windows PowerShell 5.1 console.'
}
if ([Threading.Thread]::CurrentThread.ApartmentState -ne [Threading.ApartmentState]::STA) {
    throw 'Run Windows PowerShell 5.1 with -STA.'
}

Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class LotusLabClipboard {
    [DllImport("user32.dll")] public static extern bool OpenClipboard(IntPtr owner);
    [DllImport("user32.dll")] public static extern bool CloseClipboard();
    [DllImport("user32.dll")] public static extern IntPtr GetClipboardOwner();
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window, out uint processId);
    [DllImport("user32.dll")] public static extern IntPtr GetClipboardData(uint format);
}
'@

if ($ChildOf -ne 0) {
    $opened = $false
    try {
        $deadline = [Diagnostics.Stopwatch]::StartNew()
        while (!($opened = [LotusLabClipboard]::OpenClipboard([IntPtr]::Zero)) -and $deadline.ElapsedMilliseconds -lt 2000) {
            Start-Sleep -Milliseconds 25
        }
        if (!$opened) { Write-Output 'Clipboard unavailable.'; exit 1 }
        $owner = [LotusLabClipboard]::GetClipboardOwner()
        [uint32] $ownerPid = 0
        $thread = [LotusLabClipboard]::GetWindowThreadProcessId($owner, [ref] $ownerPid)
        if ($owner -eq [IntPtr]::Zero -or $thread -eq 0 -or $ownerPid -ne $ChildOf) {
            Write-Output 'Clipboard owner is not the parent; formats were not requested.'
            exit 1
        }
        'Owner matches parent.'
        'CF_BITMAP available={0}' -f ([LotusLabClipboard]::GetClipboardData(2) -ne [IntPtr]::Zero)
        'CF_DIB available={0}' -f ([LotusLabClipboard]::GetClipboardData(8) -ne [IntPtr]::Zero)
    } finally {
        if ($opened) { [void] [LotusLabClipboard]::CloseClipboard() }
    }
    return
}

$bitmap = [Drawing.Bitmap]::new(2, 2)
$child = $null
try {
    $bitmap.SetPixel(0, 0, [Drawing.Color]::Red)
    $bitmap.SetPixel(1, 0, [Drawing.Color]::Green)
    $bitmap.SetPixel(0, 1, [Drawing.Color]::Blue)
    $bitmap.SetPixel(1, 1, [Drawing.Color]::White)
    $data = [Windows.Forms.DataObject]::new()
    $data.SetData([Windows.Forms.DataFormats]::Bitmap, $bitmap)
    [Windows.Forms.Clipboard]::SetDataObject($data, $false)

    # Encode the invocation so a script path on an ISO needs no shell quoting.
    $path64 = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($PSCommandPath))
    $command = '& ([Text.Encoding]::Unicode.GetString([Convert]::FromBase64String(''' + $path64 + '''))) -ChildOf ' + $PID
    $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($command))
    $start = [Diagnostics.ProcessStartInfo]::new()
    $start.FileName = (Get-Process -Id $PID).Path
    $start.Arguments = '-NoProfile -NonInteractive -STA -EncodedCommand ' + $encoded
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.WindowStyle = [Diagnostics.ProcessWindowStyle]::Hidden
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    $child = [Diagnostics.Process]::Start($start)
    $stdout = $child.StandardOutput.ReadToEndAsync()
    $stderr = $child.StandardError.ReadToEndAsync()
    $deadline = [Diagnostics.Stopwatch]::StartNew()
    while (!$child.HasExited -and $deadline.ElapsedMilliseconds -lt 10000) {
        [Windows.Forms.Application]::DoEvents()
        Start-Sleep -Milliseconds 10
    }
    if (!$child.HasExited) {
        $child.Kill()
        throw 'Child timed out; clipboard results unavailable.'
    }
    $child.WaitForExit()
    if ($stdout.Result) { Write-Output $stdout.Result.TrimEnd() }
    if ($child.ExitCode -ne 0) { throw 'Child failed; clipboard results unavailable.' }
} finally {
    if ($child) { $child.Dispose() }
    $bitmap.Dispose()
}
