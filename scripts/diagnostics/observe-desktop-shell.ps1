# Observe desktop ownership from the same interactive session as Lotus.
# Never starts Explorer, enumerates file paths, or changes shell configuration.
[CmdletBinding()]
param(
    [ValidateRange(0, 300)][int] $Seconds = 0,
    [switch] $IncludeTransparency
)

$ErrorActionPreference = 'Stop'
if (-not ('LotusLab.DesktopOwner' -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
namespace LotusLab {
    public static class DesktopOwner {
        [DllImport("user32.dll")]
        public static extern IntPtr GetShellWindow();
        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        private static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string name, string title);
        [DllImport("user32.dll")]
        private static extern bool IsWindowVisible(IntPtr window);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        private static extern int GetWindowText(IntPtr window, System.Text.StringBuilder title, int length);
        [DllImport("user32.dll")]
        private static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        private static extern IntPtr GetProp(IntPtr window, string key);

        public static uint ProcessId(IntPtr window) {
            uint pid;
            return window != IntPtr.Zero && GetWindowThreadProcessId(window, out pid) != 0 ? pid : 0;
        }
        public static string Ownership(IntPtr shell, uint owner) {
            if (shell == IntPtr.Zero) return "Absent";
            if (owner == 0) return "Changing";
            IntPtr host = FindWindowEx(IntPtr.Zero, IntPtr.Zero, "Lotus.DesktopHost", null);
            if (host == IntPtr.Zero) return "Other";
            if (shell == host) return "Wallpaper";
            if (ProcessId(host) == owner) return "Supervisor";
            if (GetProp(host, "Lotus.DesktopView.Process").ToInt64() != owner) return "Other";
            return GetProp(shell, "Lotus.DesktopView.Ready") == shell ? "DesktopChild" : "StartingChild";
        }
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

if ($IncludeTransparency -and -not ('LotusLab.Transparency' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
namespace LotusLab {
    public static class Transparency {
        // Private Windows 11 diagnostic. Only read the state that uDWM queries.
        // A successful query may return no data before the first publication.
        [DllImport("ntdll.dll", ExactSpelling = true)]
        private static extern uint NtQueryWnfStateData(
            ref ulong name, IntPtr typeId, IntPtr scope, out uint stamp,
            out uint value, ref uint size);

        public static string Describe(uint status, uint size, uint value) {
            if (status == 0xc0000022) return "AccessDenied";
            if (status == 0xc0000034) return "NameNotFound";
            if (status != 0) return "QueryFailed 0x" + status.ToString("X8");
            if (size == 0) return "NoData";
            if (size != 4 || value > 1) return "UnexpectedData";
            return value == 1 ? "Enabled" : "Disabled";
        }

        public static string Read() {
            // WNF_IMSN_TRANSPARENCYPOLICY (identifier present in 26H2 twinui.pcshell).
            ulong name = 0x0F950324A3BC4035UL;
            uint size = 4, stamp, value;
            try {
                uint status = NtQueryWnfStateData(ref name, IntPtr.Zero, IntPtr.Zero,
                    out stamp, out value, ref size);
                return Describe(status, size, value);
            } catch (EntryPointNotFoundException) {
                return "Unsupported";
            }
        }
    }
}
'@
}

$timer = [Diagnostics.Stopwatch]::StartNew()
$last = ''
do {
    $shellWindow = [LotusLab.DesktopOwner]::GetShellWindow()
    $desktop = $shellWindow -ne [IntPtr]::Zero
    $owner = [LotusLab.DesktopOwner]::ProcessId($shellWindow)
    $ownership = [LotusLab.DesktopOwner]::Ownership($shellWindow, $owner)
    if ($shellWindow -ne [LotusLab.DesktopOwner]::GetShellWindow() -or
        $owner -ne [LotusLab.DesktopOwner]::ProcessId($shellWindow)) { $ownership = 'Changing' }
    $lotusOwnsDesktop = $ownership -in 'Wallpaper','Supervisor','DesktopChild','StartingChild'
    $bars = [LotusLab.DesktopOwner]::Count('Shell_TrayWnd', $false, $false) +
        [LotusLab.DesktopOwner]::Count('Shell_SecondaryTrayWnd', $false, $false)
    $receivers = [LotusLab.DesktopOwner]::Count('Shell_TrayWnd', $false, $true)
    $folders = [LotusLab.DesktopOwner]::Count('CabinetWClass', $true, $false)
    $hosts = [LotusLab.DesktopOwner]::Count('Lotus.DesktopHost', $false, $false)
    $current = "$shellWindow/$owner/$ownership/$bars/$receivers/$folders/$hosts"
    if ($IncludeTransparency) {
        $policy = [LotusLab.Transparency]::Read()
        $current += "/$policy"
    }
    if ($current -ne $last) {
        $observation = [ordered]@{
            ElapsedMs = $timer.ElapsedMilliseconds
            ShellWindow = $desktop
            ShellProcessId = $owner
            DesktopOwner = $ownership
            LotusOwnsDesktop = $lotusOwnsDesktop
            TaskbarsIncludingHidden = $bars
            LotusTrayReceivers = $receivers
            LotusDesktopHosts = $hosts
            VisibleFolderWindows = $folders
        }
        if ($IncludeTransparency) {
            $observation.TransparencyPolicy = $policy
        }
        [pscustomobject] $observation
        $last = $current
    }
    if ($timer.Elapsed.TotalSeconds -ge $Seconds) { break }
    Start-Sleep -Milliseconds 250
} while ($true)
