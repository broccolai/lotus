# Disposable interactive guest only. With no editor PID this only queries the service.
[CmdletBinding()]
param([ValidateRange(1, 2147483647)][int] $EditorProcessId)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$root = 'C:\LotusLab'
if ([Environment]::MachineName -ne 'LOTUSLAB' -or
    [Security.Principal.WindowsIdentity]::GetCurrent().Name -ne 'LOTUSLAB\Tester' -or
    $env:LOCALAPPDATA -ne [Environment]::GetFolderPath('LocalApplicationData')) {
    throw 'Requires the disposable LOTUSLAB\Tester session.'
}
$marker = Get-Item -LiteralPath "$root\guest-only" -Force
if ($marker.PSIsContainer -or ($marker.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
    ((Get-Item -LiteralPath $root -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
    throw 'Requires the ordinary lab directory and guest-only marker.'
}
if (-not [Environment]::Is64BitProcess -or
    (Get-FileHash "$env:windir\System32\twinui.pcshell.dll").Hash -ne
    '72D8178D3F27C65B7365EC23ECDAAB80DE6F6D3B70B36B4048344DB7050B9506' -or
    (Get-FileHash "$env:windir\explorer.exe").Hash -ne
    '80B21E6F70524EFD84037A4EDA479DDC4BC55C0D6C1A33439B85A554E740F30C') {
    throw 'Requires the inspected x64 26100.8875 images.'
}

Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;

public static class EmojiService
{
    [ComImport, Guid("6d5140c1-7436-11ce-8034-00aa006009fa"),
     InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface Provider
    {
        [PreserveSig]
        int QueryService(ref Guid sid, ref Guid iid, out Keyboard keyboard);
    }

    [ComImport, Guid("9516d866-ca0f-40ca-8997-efa618b50f99"),
     InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface Keyboard
    {
        [PreserveSig] int GetIsSystemInputApp([MarshalAs(UnmanagedType.LPWStr)] string appId, out int value);
        [PreserveSig] int OnShellHotKey(int kind);
    }

    [DllImport("ole32.dll")]
    static extern int CoCreateInstance(ref Guid clsid, IntPtr outer, uint context,
                                       ref Guid iid, out Provider provider);
    [DllImport("user32.dll")]
    static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")]
    static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);

    public static string Run(uint editor)
    {
        Guid shell = new Guid("c2f03a33-21f5-47fa-b4bb-156362a2f239");
        Guid providerId = typeof(Provider).GUID;
        Provider provider;
        int hr = CoCreateInstance(ref shell, IntPtr.Zero, 4, ref providerId, out provider);
        if (hr != 0 || provider == null) return "ImmersiveShell 0x" + hr.ToString("X8") + " unavailable";

        Guid sid = typeof(Keyboard).GUID, iid = sid;
        Keyboard keyboard;
        hr = provider.QueryService(ref sid, ref iid, out keyboard);
        if (hr != 0 || keyboard == null) return "QueryService 0x" + hr.ToString("X8") + " unavailable";
        if (editor == 0) return "QueryService 0x00000000 available";

        uint pid;
        if (GetWindowThreadProcessId(GetForegroundWindow(), out pid) == 0 || pid != editor)
            return "Skipped: editor is not foreground";
        hr = keyboard.OnShellHotKey(1);
        return "OnShellHotKey(1) 0x" + hr.ToString("X8");
    }
}
"@
[EmojiService]::Run($EditorProcessId)
