# Query availability only. No activation method has been verified for this build.
[CmdletBinding()]
param(
    [ValidateSet('Keyboard', 'Identity', 'Monitor', 'Frame', 'InputLayout', 'Layout',
                 'Messages', 'RudeWindow', 'Lifetime', 'Lifetime2', 'ViewEvents')]
    [string]$Check = 'Keyboard'
)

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
if ([Threading.Thread]::CurrentThread.GetApartmentState() -ne 'STA' -or
    -not [Environment]::Is64BitProcess -or
    (Get-FileHash "$env:windir\System32\twinui.pcshell.dll").Hash -ne
    '9F86CDEA28FAB3AB287EBC93EA70F4E9BFFFE44095B14FC29E973E48F857C00E' -or
    (Get-FileHash "$env:windir\explorer.exe").Hash -ne
    'D01D48A0FA6FA89FA408B1927EEE1C3793ECF75B13E2C35C4DC2E5FA043AC3D5') {
    throw 'Requires an x64 STA and the inspected 26H2 images.'
}

# One fixed SID/IID pair per process. Never call a method on the returned object.
$keyboard = '9516d866-ca0f-40ca-8997-efa618b50f99'
$lifetime = 'fd6bd19e-e84f-455b-9fc9-1b00953fca50'
$pairs = @{
    Keyboard = $keyboard, $keyboard
    Identity = $keyboard, '00000000-0000-0000-c000-000000000046'
    Monitor = '47094e3a-0cf2-430f-806f-cf9e4f0f12dd', '4d4c1e64-e410-4faa-bafa-59ca069bfec2'
    Frame = 'd8c26227-b75e-4d8b-ac8c-c463a34ed11e'
    InputLayout = 'e42fa914-60b0-4745-87eb-eb5bba7a0e56', '260b6f30-f9bc-452d-be7e-d8bdc0ea3a0a'
    Layout = 'e2304c77-d2a6-43ae-8240-087e7e510fe8', 'd770b2ad-8f5e-4b8e-b3df-f05a2ab5287c'
    Messages = 'fc62ce95-8396-401a-b74f-88df0d75e112'
    RudeWindow = 'a240bbbd-d294-480c-8d38-3786056363f1'
    Lifetime = $lifetime, '69c083b1-7f6f-490d-9d77-c0219a95b25d'
    Lifetime2 = $lifetime, '48f4e2d1-eeba-461e-8f8f-6353da1a3aca'
    ViewEvents = '6d7258b3-08e8-4142-9b9f-64ecaee6a99f', 'f5ef6433-2dc3-4aeb-b387-7c6cba1c012e'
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
        int QueryService(ref Guid sid, ref Guid iid, out IntPtr result);
    }

    [DllImport("ole32.dll")]
    static extern int CoCreateInstance(ref Guid clsid, IntPtr outer, uint context,
                                       ref Guid iid, out Provider provider);

    public static string Run(Guid sid, Guid iid)
    {
        Guid shell = new Guid("c2f03a33-21f5-47fa-b4bb-156362a2f239");
        Guid providerId = typeof(Provider).GUID;
        Provider provider;
        int hr = CoCreateInstance(ref shell, IntPtr.Zero, 4, ref providerId, out provider);
        if (hr != 0 || provider == null) return "ImmersiveShell 0x" + hr.ToString("X8") + " unavailable";

        IntPtr result;
        hr = provider.QueryService(ref sid, ref iid, out result);
        if (hr < 0 || result == IntPtr.Zero) return "QueryService 0x" + hr.ToString("X8") + " unavailable";
        Marshal.Release(result);
        return "QueryService 0x" + hr.ToString("X8") + (hr == 0 ? " available" : " unexpected status");
    }
}
"@
$pair = @($pairs[$Check])
if ($Check -ne 'Keyboard') { Write-Output "Check $Check" }
[EmojiService]::Run($pair[0], $pair[-1])
