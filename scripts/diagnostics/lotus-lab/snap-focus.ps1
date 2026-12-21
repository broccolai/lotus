# One editor per hidden-console process. See docs/research/snap-focus.md.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidateSet('A','B')][string]$Editor,
    [Parameter(Mandatory)][ValidatePattern('^[a-zA-Z0-9-]{1,40}$')][string]$Run
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$root = 'C:\LotusLab'
if ([Environment]::MachineName -ne 'LOTUSLAB' -or
    [Security.Principal.WindowsIdentity]::GetCurrent().Name -ne 'LOTUSLAB\Tester' -or
    -not [Environment]::Is64BitProcess -or
    [Threading.Thread]::CurrentThread.GetApartmentState() -ne 'STA') {
    throw 'Requires x64 Windows PowerShell STA in the disposable LOTUSLAB\Tester guest.'
}
$marker = Get-Item -LiteralPath "$root\guest-only" -Force
if ($marker.PSIsContainer -or ($marker.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
    ((Get-Item -LiteralPath $root -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
    throw 'Requires the ordinary lab directory and guest-only marker.'
}

Add-Type -ReferencedAssemblies System.Windows.Forms,System.Drawing -TypeDefinition @"
using System;
using System.Drawing;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Windows.Forms;

public static class SnapFocus {
    [StructLayout(LayoutKind.Sequential)]
    struct Gui {
        public int size, flags;
        public IntPtr active, focus, capture, menu, move, caret;
        public int left, top, right, bottom;
    }

    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern bool GetGUIThreadInfo(uint thread, ref Gui info);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    static extern int GetClassName(IntPtr hwnd, StringBuilder name, int count);
    [DllImport("user32.dll")] static extern bool IsWindowArranged(IntPtr hwnd);
    [DllImport("kernel32.dll")] static extern ulong GetTickCount64();

    static string Window(IntPtr hwnd) {
        if (hwnd == IntPtr.Zero) return "-";
        uint pid;
        uint tid = GetWindowThreadProcessId(hwnd, out pid);
        var name = new StringBuilder(256);
        GetClassName(hwnd, name, name.Capacity);
        return hwnd + "/" + pid + "/" + tid + "/" + name;
    }

    public static void Run(string id, string path) {
        using (var file = new FileStream(path, FileMode.CreateNew, FileAccess.Write, FileShare.Read))
        using (var log = new StreamWriter(file))
        using (var form = new Form())
        using (var timer = new Timer()) {
            log.AutoFlush = true;
            form.Text = "Snap editor " + id;
            form.StartPosition = FormStartPosition.Manual;
            form.Bounds = new Rectangle(id == "A" ? 40 : 350, 110, 360, 270);
            var edit = new TextBox { Multiline = true, Dock = DockStyle.Fill };
            form.Controls.Add(edit);
            log.WriteLine("ms\tevent\tform\tedit\tforeground\tactive\tfocus\tarranged\tbounds\tlength\txCount");
            string last = null;
            ulong start = GetTickCount64(), previous = 0;
            Action<string> sample = reason => {
                ulong now = GetTickCount64();
                IntPtr fg = GetForegroundWindow();
                var gui = new Gui { size = Marshal.SizeOf(typeof(Gui)) };
                bool ok = GetGUIThreadInfo(0, ref gui);
                string front = Window(fg);
                string active = ok ? Window(gui.active) : "?";
                string focus = ok ? Window(gui.focus) : "?";
                if (fg != GetForegroundWindow()) front = "race";
                string state = String.Join("\t", Window(form.Handle), Window(edit.Handle),
                    front, active, focus, IsWindowArranged(form.Handle).ToString(),
                    form.Bounds.ToString(), edit.TextLength.ToString(),
                    (edit.TextLength - edit.Text.Replace("x", "").Length).ToString());
                if (reason == "tick" && state == last && now - previous < 250) return;
                log.WriteLine(now + "\t" + reason + "\t" + state);
                last = state;
                previous = now;
            };
            form.Shown += delegate { sample("shown"); timer.Start(); };
            edit.TextChanged += delegate { sample("change"); };
            timer.Interval = 40;
            timer.Tick += delegate {
                sample("tick");
                if (GetTickCount64() - start >= 90000) form.Close();
            };
            form.FormClosing += delegate { timer.Stop(); sample("closing"); };
            Application.Run(form);
        }
    }
}
"@
[SnapFocus]::Run($Editor, "$root\snap-focus-$Run-$Editor.tsv")
