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
        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        private static extern int GetWindowText(IntPtr window, System.Text.StringBuilder title, int length);
        public static int Count(string name, bool visibleOnly, bool lotusReceiver) {
            int count = 0;
            IntPtr window = IntPtr.Zero;
            for (int i = 0; i < 1024; i++) {
                window = FindWindowEx(IntPtr.Zero, window, name, null);
                if (window == IntPtr.Zero) break;
                if (visibleOnly && !IsWindowVisible(window)) continue;
                bool receiver = false;
                if (name == "Shell_TrayWnd" && !IsWindowVisible(window)) {
                    var title = new System.Text.StringBuilder(64);
                    GetWindowText(window, title, title.Capacity);
                    receiver = title.ToString() == "Lotus Notification Area";
                }
                if (receiver == lotusReceiver) count++;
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
    $bars = [LotusLab.Desktop]::Count('Shell_TrayWnd', $false, $false) +
        [LotusLab.Desktop]::Count('Shell_SecondaryTrayWnd', $false, $false)
    $receivers = [LotusLab.Desktop]::Count('Shell_TrayWnd', $false, $true)
    $folders = [LotusLab.Desktop]::Count('CabinetWClass', $true, $false)
    $hosts = [LotusLab.Desktop]::Count('Lotus.DesktopHost', $false, $false)
    $current = "$desktop/$bars/$receivers/$folders/$hosts"
    if ($current -ne $last) {
        [pscustomobject]@{
            ElapsedMs = $timer.ElapsedMilliseconds
            ShellWindow = $desktop
            TaskbarsIncludingHidden = $bars
            LotusTrayReceivers = $receivers
            LotusDesktopHosts = $hosts
            VisibleFolderWindows = $folders
        }
        $last = $current
    }
    if ($timer.Elapsed.TotalSeconds -ge $Seconds) { break }
    Start-Sleep -Milliseconds 250
} while ($true)
