#requires -Version 5.1
# Manually invoked only in the disposable LOTUSLAB guest. Replaces its clipboard.
param([switch] $Child, [int] $OwnerPid = 0)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$root = 'C:\LotusLab'
$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
if ([Environment]::MachineName -ne 'LOTUSLAB' -or $identity.Name -ne 'LOTUSLAB\Tester' -or
    ![Environment]::Is64BitProcess -or
    $env:LOCALAPPDATA -ne [Environment]::GetFolderPath('LocalApplicationData')) {
    throw 'Requires LOTUSLAB\Tester, local profile and 64-bit PowerShell.'
}
if ((Get-Item -LiteralPath $root -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) {
    throw 'Linked lab directory refused.'
}
foreach ($path in @("$root\guest-only", "$root\lotus-shell.exe")) {
    $item = Get-Item -LiteralPath $path -Force
    if ($item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw 'Expected ordinary lab files.'
    }
}

Add-Type -AssemblyName System.Windows.Forms
$source = @'
using System;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Windows.Forms;

public sealed class LotusWin32Control : NativeWindow, IDisposable {
    const uint Format = 13;
    const string Value = "LotusLab synthetic clipboard control";
    const int WM_RENDERFORMAT = 0x0305;
    const uint GMEM_MOVEABLE = 0x0002;
    [DllImport("user32.dll", SetLastError=true)] static extern bool OpenClipboard(IntPtr owner);
    [DllImport("user32.dll")] static extern bool CloseClipboard();
    [DllImport("user32.dll")] static extern bool EmptyClipboard();
    [DllImport("user32.dll")] static extern IntPtr SetClipboardData(uint format, IntPtr data);
    [DllImport("user32.dll")] static extern IntPtr GetClipboardData(uint format);
    [DllImport("user32.dll")] static extern IntPtr GetClipboardOwner();
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
    [DllImport("kernel32.dll")] static extern IntPtr GlobalAlloc(uint flags, UIntPtr bytes);
    [DllImport("kernel32.dll")] static extern IntPtr GlobalLock(IntPtr memory);
    [DllImport("kernel32.dll")] static extern bool GlobalUnlock(IntPtr memory);
    [DllImport("kernel32.dll")] static extern IntPtr GlobalFree(IntPtr memory);
    [DllImport("kernel32.dll")] static extern UIntPtr GlobalSize(IntPtr memory);
    public int RenderCount { get; private set; }

    public LotusWin32Control() { CreateHandle(new CreateParams()); }
    public bool Publish() {
        if (!OpenClipboard(Handle)) return false;
        try {
            if (!EmptyClipboard()) return false;
            // A null handle registers delayed rendering; its return is also null on success.
            SetClipboardData(Format, IntPtr.Zero);
            return GetClipboardOwner() == Handle;
        } finally { CloseClipboard(); }
    }
    protected override void WndProc(ref Message m) {
        if (m.Msg == WM_RENDERFORMAT && m.WParam.ToInt64() == Format) {
            RenderCount++;
            byte[] bytes = System.Text.Encoding.Unicode.GetBytes(Value + "\0");
            IntPtr memory = GlobalAlloc(GMEM_MOVEABLE, (UIntPtr)bytes.Length);
            if (memory != IntPtr.Zero) {
                IntPtr data = GlobalLock(memory);
                if (data != IntPtr.Zero) {
                    Marshal.Copy(bytes, 0, data, bytes.Length);
                    GlobalUnlock(memory);
                    if (SetClipboardData(Format, memory) != IntPtr.Zero) memory = IntPtr.Zero;
                }
                if (memory != IntPtr.Zero) GlobalFree(memory);
            }
            return;
        }
        base.WndProc(ref m);
    }
    public static bool ReadExpected(int expectedPid) {
        if (expectedPid <= 0 || !OpenClipboard(IntPtr.Zero)) return false;
        try {
            uint pid;
            IntPtr owner = GetClipboardOwner();
            if (owner == IntPtr.Zero || GetWindowThreadProcessId(owner, out pid) == 0 || pid != (uint)expectedPid)
                return false;
            IntPtr memory = GetClipboardData(Format);
            int expectedBytes = (Value.Length + 1) * 2;
            if (memory == IntPtr.Zero || GlobalSize(memory).ToUInt64() < (ulong)expectedBytes) return false;
            IntPtr data = GlobalLock(memory);
            if (data == IntPtr.Zero) return false;
            try {
                for (int i = 0; i < Value.Length; i++)
                    if (Marshal.ReadInt16(data, i * 2) != Value[i]) return false;
                return Marshal.ReadInt16(data, Value.Length * 2) == 0;
            } finally { GlobalUnlock(memory); }
        } finally { CloseClipboard(); }
    }
    public void Dispose() {
        if (Handle != IntPtr.Zero) {
            if (OpenClipboard(Handle)) {
                try { if (GetClipboardOwner() == Handle) EmptyClipboard(); }
                finally { CloseClipboard(); }
            }
            DestroyHandle();
        }
    }
}
'@
Add-Type -TypeDefinition $source -ReferencedAssemblies System.Windows.Forms

if ($Child) {
    if ([LotusWin32Control]::ReadExpected($OwnerPid)) { exit 0 }
    exit 1
}

$window = $null
$process = $null
$success = $false
$renders = 0
try {
    $window = [LotusWin32Control]::new()
    if ($window.Publish()) {
        $info = [Diagnostics.ProcessStartInfo]::new()
        $info.FileName = (Join-Path $PSHOME 'powershell.exe')
        $info.Arguments = '-NoProfile -NonInteractive -File "{0}" -Child -OwnerPid {1}' -f $PSCommandPath, $PID
        $info.UseShellExecute = $false
        $info.CreateNoWindow = $true
        $info.WindowStyle = [Diagnostics.ProcessWindowStyle]::Hidden
        $process = [Diagnostics.Process]::Start($info)
        $timer = [Diagnostics.Stopwatch]::StartNew()
        while (!$process.HasExited -and $timer.ElapsedMilliseconds -lt 10000) {
            [Windows.Forms.Application]::DoEvents()
            [Threading.Thread]::Sleep(10)
        }
        if ($process.HasExited) { $success = $process.ExitCode -eq 0 }
    }
} finally {
    if ($process) {
        if (!$process.HasExited) { $process.Kill(); $process.WaitForExit() }
        $process.Dispose()
    }
    if ($window) { $renders = $window.RenderCount; $window.Dispose() }
}
[pscustomobject]@{ Success = $success; RenderCount = $renders }
