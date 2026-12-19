# Query availability only. No activation method has been verified for this build.
[CmdletBinding()]
param()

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
    '9F86CDEA28FAB3AB287EBC93EA70F4E9BFFFE44095B14FC29E973E48F857C00E' -or
    (Get-FileHash "$env:windir\explorer.exe").Hash -ne
    'D01D48A0FA6FA89FA408B1927EEE1C3793ECF75B13E2C35C4DC2E5FA043AC3D5') {
    throw 'Requires the inspected x64 26300.10251 images.'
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
    interface Keyboard {}

    [DllImport("ole32.dll")]
    static extern int CoCreateInstance(ref Guid clsid, IntPtr outer, uint context,
                                       ref Guid iid, out Provider provider);

    public static string Run()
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
        return "QueryService 0x00000000 available";
    }
}
"@
[EmojiService]::Run()
