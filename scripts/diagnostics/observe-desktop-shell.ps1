# Observe desktop ownership from the same interactive session as Lotus.
# Never starts Explorer, enumerates file paths, or changes shell configuration.
[CmdletBinding()]
param([ValidateRange(0, 300)][int] $Seconds = 0)

$ErrorActionPreference = 'Stop'
if (-not ('LotusLab.Desktop' -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
namespace LotusLab {
    public static class Desktop {
        [DllImport("user32.dll")]
        public static extern IntPtr GetShellWindow();
        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        private static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string name, string title);
        [DllImport("user32.dll")]
        private static extern bool IsWindowVisible(IntPtr window);
        public static int Count(string name, bool visibleOnly) {
            int count = 0;
            IntPtr window = IntPtr.Zero;
            for (int i = 0; i < 1024; i++) {
                window = FindWindowEx(IntPtr.Zero, window, name, null);
                if (window == IntPtr.Zero) break;
                if (!visibleOnly || IsWindowVisible(window)) count++;
            }
            return count;
        }
    }
}
"@
}

$timer = [Diagnostics.Stopwatch]::StartNew()
$last = ''
do {
    $desktop = [LotusLab.Desktop]::GetShellWindow() -ne [IntPtr]::Zero
    $bars = [LotusLab.Desktop]::Count('Shell_TrayWnd', $false) +
        [LotusLab.Desktop]::Count('Shell_SecondaryTrayWnd', $false)
    $folders = [LotusLab.Desktop]::Count('CabinetWClass', $true)
    $current = "$desktop/$bars/$folders"
    if ($current -ne $last) {
        [pscustomobject]@{
            ElapsedMs = $timer.ElapsedMilliseconds
            ShellWindow = $desktop
            TaskbarsIncludingHidden = $bars
            VisibleFolderWindows = $folders
        }
        $last = $current
    }
    if ($timer.Elapsed.TotalSeconds -ge $Seconds) { break }
    Start-Sleep -Milliseconds 250
} while ($true)
