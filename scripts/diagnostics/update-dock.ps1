# Local supervised refresh. Never launch a second shell or change sign-in policy.
[CmdletBinding()]
param([switch] $Apply, [switch] $DockOnly)

$ErrorActionPreference = 'Stop'
$release = (Resolve-Path "$PSScriptRoot\..\..\target\release").Path
if (-not ('LotusMaintenance.DockUpdate' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
namespace LotusMaintenance {
    public static class DockUpdate {
        [DllImport("user32", CharSet=CharSet.Unicode)]
        static extern IntPtr FindWindow(string cls, string title);
        [DllImport("user32")] static extern IntPtr GetShellWindow();
        [DllImport("user32")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out int pid);
        [DllImport("user32", CharSet=CharSet.Unicode)] static extern IntPtr GetProp(IntPtr hwnd, string name);
        [DllImport("user32")] static extern bool PostMessage(IntPtr hwnd, uint msg, IntPtr wp, IntPtr lp);
        [DllImport("user32")] static extern IntPtr SendMessageTimeout(IntPtr hwnd,
            uint msg, IntPtr wp, IntPtr lp, uint flags, uint timeout, out IntPtr result);
        public static int Owner() {
            IntPtr host = FindWindow("Lotus.DesktopHost", null);
            IntPtr shell = GetShellWindow();
            int pid, owner;
            if (host == IntPtr.Zero || shell == IntPtr.Zero ||
                GetWindowThreadProcessId(host, out pid) == 0 ||
                GetWindowThreadProcessId(shell, out owner) == 0) return 0;
            return owner == pid || GetProp(host, "Lotus.DesktopView.Process").ToInt64() == owner
                ? pid : 0;
        }
        public static bool Ready(int pid) {
            IntPtr hwnd = FindWindow("Lotus.NativeWindow", "Lotus");
            int owner;
            IntPtr result;
            return hwnd != IntPtr.Zero && GetWindowThreadProcessId(hwnd, out owner) != 0 &&
                owner == pid && GetProp(hwnd, "Lotus.Standalone.Ready") != IntPtr.Zero &&
                SendMessageTimeout(hwnd, 0, IntPtr.Zero, IntPtr.Zero, 3, 150, out result) != IntPtr.Zero;
        }
        public static bool Restart(int supervisor) {
            // Same command as the host's Restart Lotus menu entry.
            IntPtr hwnd = FindWindow("Lotus.DesktopHost", null);
            return hwnd != IntPtr.Zero && Owner() == supervisor && hwnd == FindWindow("Lotus.DesktopHost", null)
                && PostMessage(hwnd, 0x8000 + 56, new IntPtr(3), IntPtr.Zero);
        }
    }
}
'@
}

$supervisor = [LotusMaintenance.DockUpdate]::Owner()
if (!$supervisor) { throw 'No Lotus supervisor owns this desktop.' }
$launcher = (Get-Process -Id $supervisor).Path
$directory = Split-Path -Parent $launcher
$policy = (Get-Item 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Policies\System').GetValue('Shell').Trim('"')
$trial = (Split-Path -Parent $directory) -eq "$env:LOCALAPPDATA\Programs\LotusTrial"
$daily = "$env:LOCALAPPDATA\Programs\LotusShell\lotus-shell.exe"
if ((Split-Path -Leaf $launcher) -ne 'lotus-shell.exe' -or
    (!$trial -and $launcher -ne $daily -and $launcher -ne "$env:LOCALAPPDATA\Programs\Lotus\lotus-shell.exe") -or
    ($policy -ne $launcher -and !($trial -and $policy -eq $daily)) -or
    ((Get-Item -LiteralPath $directory).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
    throw 'Unexpected active supervisor or sign-in policy.'
}
$target = Join-Path $directory 'lotus.exe'
function Get-SupervisedDock {
    Get-CimInstance Win32_Process -Filter "Name='lotus.exe' AND ParentProcessId=$supervisor" |
        Where-Object { $_.ExecutablePath -eq $target -and $_.CommandLine -match ' --standalone-shell( |$)' }
}

function Assert-DockOwner {
    if ([LotusMaintenance.DockUpdate]::Owner() -ne $supervisor -or
        (Get-Process -Id $supervisor).Path -ne $launcher) { throw 'Supervisor changed.' }
    if (Get-Process -Name lotus-settings -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -eq "$directory\lotus-settings.exe" }) {
        throw 'Close Lotus Settings before refreshing the dock.'
    }
}

function Wait-HealthyDock([int] $Previous) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $stable = 0
    $last = 0
    do {
        Start-Sleep -Milliseconds 400
        if ([LotusMaintenance.DockUpdate]::Owner() -ne $supervisor) { break }
        $dock = @(Get-SupervisedDock)
        if ($dock.Count -eq 1 -and $dock[0].ProcessId -ne $Previous -and
            [LotusMaintenance.DockUpdate]::Ready($dock[0].ProcessId)) {
            if ($last -ne $dock[0].ProcessId) { $stable = 0 }
            $last = $dock[0].ProcessId
            $stable++
            if ($stable -ge 3) { return $last }
        } else { $stable = 0 }
    # Allow the supervisor's 30 startup probes and one replacement to finish
    # before rolling the installation back under the recovering supervisor.
    } while ($timer.Elapsed.TotalSeconds -lt 45)
    throw 'No stable, responsive dock under the original supervisor.'
}

Assert-DockOwner
$old = @(Get-SupervisedDock)
if ($old.Count -ne 1 -or ![LotusMaintenance.DockUpdate]::Ready($old[0].ProcessId)) {
    throw 'Expected one responsive dock.'
}
$id = [guid]::NewGuid()
$files = if ($DockOnly) { 'lotus.exe' } else { 'lotus-settings.exe','lotus.exe' }
$changes = foreach ($name in $files) {
    $source = Join-Path $release $name
    $file = Join-Path $directory $name
    if ((Get-Item -LiteralPath $file).Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "Unexpected link at $file" }
    $hash = (Get-FileHash -LiteralPath $source).Hash
    $previous = (Get-FileHash -LiteralPath $file).Hash
    if ($hash -ne $previous) {
        [pscustomobject]@{ File=$file; Source=$source; Hash=$hash; Previous=$previous
            Stage="$file.$id.new"; Backup="$file.$id.previous"; Moved=$false; Installed=$false }
    }
}
if (!$changes) { Write-Output 'Already up to date.'; return }
if (!$Apply) { Write-Output "Ready to refresh $($changes.File -join ', ') under supervisor $supervisor."; return }
$requested = $false
try {
    foreach ($item in $changes) {
        [IO.File]::Copy($item.Source, $item.Stage)
        if ((Get-FileHash -LiteralPath $item.Stage).Hash -ne $item.Hash) { throw 'Bad staged hash.' }
    }
    Assert-DockOwner
    if (![LotusMaintenance.DockUpdate]::Ready($old[0].ProcessId)) { throw 'Dock changed.' }
    foreach ($item in $changes) {
        if ((Get-FileHash -LiteralPath $item.File).Hash -ne $item.Previous) { throw 'Installation changed.' }
        [IO.File]::Move($item.File, $item.Backup)
        $item.Moved = $true
        [IO.File]::Move($item.Stage, $item.File)
        $item.Installed = $true
    }
    $requested = [LotusMaintenance.DockUpdate]::Restart($supervisor)
    if (!$requested) { throw 'Restart request failed.' }
    $newDock = Wait-HealthyDock $old[0].ProcessId
    Write-Output "Dock $newDock responded under supervisor $supervisor. Backup suffix .$id.previous"
} catch {
    $failure = $_
    foreach ($item in $changes) {
        if (!$item.Moved) { continue }
        if ($item.Installed) {
            if ((Get-FileHash -LiteralPath $item.File).Hash -ne $item.Hash) { throw "Concurrent change. Backup at $($item.Backup)" }
            [IO.File]::Move($item.File, $item.Stage)
        }
        [IO.File]::Move($item.Backup, $item.File)
    }
    if ($requested -and [LotusMaintenance.DockUpdate]::Owner() -eq $supervisor) {
        $current = @(Get-SupervisedDock)
        $exclude = if ($current.Count -eq 1) { $current[0].ProcessId } else { 0 }
        if ([LotusMaintenance.DockUpdate]::Restart($supervisor)) {
            Write-Warning "Restored previous dock $(Wait-HealthyDock $exclude)."
        }
    }
    throw $failure
} finally {
    foreach ($item in $changes) {
        if ([IO.File]::Exists($item.Stage)) { [IO.File]::Delete($item.Stage) }
    }
}
