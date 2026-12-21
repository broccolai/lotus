#requires -Version 5.1
# Passive companion to one LOTUSNOTIFY send. Run in a fresh guest process.
param()

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$principal = [Security.Principal.WindowsPrincipal]::new($identity)
if ([Environment]::MachineName -ne 'LOTUSLAB' -or $identity.Name -ne 'LOTUSLAB\Tester' -or
    $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator) -or
    -not [Environment]::Is64BitProcess -or -not [Environment]::UserInteractive -or
    [Diagnostics.Process]::GetCurrentProcess().SessionId -eq 0 -or
    $env:LOCALAPPDATA -ne [Environment]::GetFolderPath('LocalApplicationData')) {
    throw 'Requires the non-elevated interactive x64 LOTUSLAB\Tester session.'
}
$root = Get-Item -LiteralPath 'C:\LotusLab' -Force
$marker = Get-Item -LiteralPath 'C:\LotusLab\guest-only' -Force
if (-not $root.PSIsContainer -or $marker.PSIsContainer -or
    (($root.Attributes -bor $marker.Attributes) -band [IO.FileAttributes]::ReparsePoint)) {
    throw 'Requires an ordinary lab directory and guest-only marker.'
}
if ((Get-FileHash "$env:windir\System32\twinui.pcshell.dll").Hash -ne
    '9F86CDEA28FAB3AB287EBC93EA70F4E9BFFFE44095B14FC29E973E48F857C00E' -or
    (Get-FileHash "$env:windir\explorer.exe").Hash -ne
    'D01D48A0FA6FA89FA408B1927EEE1C3793ECF75B13E2C35C4DC2E5FA043AC3D5') {
    throw 'Requires the inspected Explorer and twinui.pcshell images.'
}

Add-Type -TypeDefinition @'
using System;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Text;

public static class BannerObserver {
    delegate bool Visit(IntPtr hwnd, IntPtr context);
    [StructLayout(LayoutKind.Sequential)]
    struct Rect { public int left, top, right, bottom; }
    [DllImport("user32.dll")] static extern IntPtr GetShellWindow();
    [DllImport("user32.dll")] static extern IntPtr GetTaskmanWindow();
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    static extern IntPtr FindWindow(string className, string title);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll")] static extern bool EnumThreadWindows(int tid, Visit visit, IntPtr context);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr hwnd, out Rect rect);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    static extern int GetClassName(IntPtr hwnd, StringBuilder name, int count);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    static extern IntPtr GetProp(IntPtr hwnd, string key);
    [DllImport("dwmapi.dll")]
    static extern int DwmGetWindowAttribute(IntPtr hwnd, int attr, out uint value, int size);
    [DllImport("ntdll.dll")]
    static extern uint NtQueryWnfStateData(ref ulong name, IntPtr type, IntPtr scope,
        out uint stamp, [Out] byte[] buffer, ref uint size);

    static string Stamp(ulong name) {
        // Only the change stamp leaves this call. Never interpret or log state data.
        byte[] scratch = new byte[4096];
        uint stamp, size = (uint)scratch.Length;
        uint status = NtQueryWnfStateData(ref name, IntPtr.Zero, IntPtr.Zero, out stamp, scratch, ref size);
        return status == 0 ? stamp.ToString() : "nt:" + status.ToString("X8");
    }
    static string Attribute(IntPtr hwnd, int id) {
        uint value;
        int hr = DwmGetWindowAttribute(hwnd, id, out value, 4);
        return hr.ToString("X8") + "/" + (hr == 0 ? value.ToString() : "?");
    }
    static uint Owner(IntPtr hwnd) {
        uint pid;
        return hwnd != IntPtr.Zero && GetWindowThreadProcessId(hwnd, out pid) != 0 ? pid : 0;
    }
    static void TaskList(StringBuilder row) {
        // The controller property and the kernel's task-list destination
        // belong to separate registrations. Never send a probe message.
        IntPtr tray = FindWindow("Shell_TrayWnd", null);
        IntPtr band = tray == IntPtr.Zero ? IntPtr.Zero : GetProp(tray, "TaskbandHWND");
        uint trayPid = Owner(tray), bandPid = Owner(band);
        row.AppendFormat(" trayPid={0} bandPid={1}", trayPid, bandPid);
        try {
            IntPtr task = GetTaskmanWindow();
            uint pid = Owner(task);
            row.AppendFormat(" taskPid={0} taskIsTray={1} taskIsBand={2}", pid,
                pid == 0 || trayPid == 0 ? "?" : (task == tray).ToString(),
                pid == 0 || bandPid == 0 ? "?" : (task == band).ToString());
        } catch (EntryPointNotFoundException) { row.Append(" taskPid=?"); }
    }
    static void WindowsFor(Process host, StringBuilder row) {
        row.AppendFormat(" host={0}", host.Id);
        int count = 0;
        foreach (ProcessThread thread in host.Threads) {
            EnumThreadWindows(thread.Id, delegate(IntPtr hwnd, IntPtr unused) {
                var name = new StringBuilder(128);
                if (Owner(hwnd) != host.Id || GetClassName(hwnd, name, name.Capacity) == 0 ||
                    name.ToString() != "Windows.UI.Core.CoreWindow") return true;
                Rect r;
                string bounds = GetWindowRect(hwnd, out r)
                    ? String.Format("{0},{1},{2},{3}", r.left, r.top, r.right, r.bottom) : "?";
                IntPtr layout = GetProp(hwnd, "CoreWindowResizeManager_ShouldWaitForLayoutCompletion");
                row.AppendFormat(" [hwnd={0:X} rect={1} visible={2} cloak={3} layout={4} freeze={5}]",
                    hwnd.ToInt64(), bounds, IsWindowVisible(hwnd), Attribute(hwnd, 14),
                    layout == IntPtr.Zero ? "?" : layout.ToInt64() == 1 ? "1" : "other", Attribute(hwnd, 15));
                count++;
                return true;
            }, IntPtr.Zero);
        }
        row.AppendFormat(" observed={0}", count);
    }
    public static string Sample(int session) {
        var row = new StringBuilder();
        row.AppendFormat("logon={0} published={1}", Stamp(0x0D83063EA3BE3835UL), Stamp(0x0D83063EA3BD0035UL));
        IntPtr shell = GetShellWindow();
        IntPtr receiver = shell == IntPtr.Zero ? IntPtr.Zero : GetProp(shell, "Lotus.ViewEventReceiver");
        row.AppendFormat(" shellPid={0} receiverPid={1}", Owner(shell), Owner(receiver));
        TaskList(row);
        foreach (Process host in Process.GetProcessesByName("ShellExperienceHost")) {
            using (host) {
                try {
                    if (host.SessionId == session) WindowsFor(host, row);
                } catch (InvalidOperationException) { row.Append(" hostRace"); }
                  catch (System.ComponentModel.Win32Exception) { row.Append(" hostUnknown"); }
            }
        }
        return row.ToString();
    }
}
'@

$session = [Diagnostics.Process]::GetCurrentProcess().SessionId
$clock = [Diagnostics.Stopwatch]::StartNew()
while ($clock.ElapsedMilliseconds -lt 38000) {
    $start = $clock.ElapsedMilliseconds
    $utc = [DateTime]::UtcNow.ToString('o')
    $sample = [BannerObserver]::Sample($session)
    "BANNER utc=$utc ms=$start cost=$($clock.ElapsedMilliseconds - $start) $sample"
    $delay = 250 - ($clock.ElapsedMilliseconds - $start)
    if ($delay -gt 0) { Start-Sleep -Milliseconds $delay }
}
"END ms=$($clock.ElapsedMilliseconds)"
