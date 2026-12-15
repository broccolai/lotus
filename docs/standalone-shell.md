# Standalone Lotus experiment

The experiment asks whether Windows can provide folder windows and system controls while Lotus runs without an Explorer desktop. It does not register a shell or change the system at sign-in. For full sign-in testing use a disposable Windows VM with a snapshot, an independent way to open Task Manager, and an already shell-free interactive session. A normal Windows desktop, including a default Windows Sandbox session, already has a shell.

## Verified on a separate Win32 desktop

On Windows 11 Pro build 26200, an alternate desktop created with CreateDesktopW had no shell or taskbar. The test launched the branch executable there with a temporary local app data directory, a test profile folder, and auto-hide disabled. The lab has a separate single-instance mutex so the installed Lotus process can stay on the ordinary desktop.

Two launches produced a visible dock. Window messages addressed to the lab dock and Search invoked **> files** three times. Each opened a visible CabinetWClass window on the alternate desktop. The repeat run verified the test folder title twice and exited via **> quit**. No shell or taskbar was observed there, and the original desktop shell and taskbar handles were unchanged.

A separate run exercised the switcher with three minimized fixture windows. Calling begin, cycle and commit opened the switcher and restored one window. This used temporary instrumentation and no physical Alt+Tab. The standalone **> show desktop** command minimized eligible windows, skipped pre-minimized and non-minimizable windows, ignored a closed target, and left a newly opened window alone on restore. Quitting while the desktop was showing also restored the windows Lotus minimized.

One inactive desktop case still needs investigation. Destroying the newly activated test window before opening Search led to a roughly two-second pause inside native activation. Keeping that window alive avoided the pause. The command completed in both cases.

This checks folder delegation within one existing Windows logon. The original Explorer session was still available. A separate desktop is not a security boundary and does not prove cold sign-in, physical keyboard routing, or behavior without any Explorer shell in the session.

## Running the experiment

Build lotus-app and lotus-settings-window with Cargo using the locked dependencies. Keep lotus.exe and lotus-settings.exe together. No Lotus bridge DLLs are needed for this mode. Run the following in the guest from a console that stays available after Lotus exits.

    .\lotus.exe --standalone-shell

The launch guard rejects a registered desktop shell or an existing taskbar, even a hidden one. A negative check is only a snapshot. It does not prove the machine is isolated. Never run the experiment during ordinary sign-in. Launching without the flag follows the ordinary Lotus startup path.

The lab uses %LOCALAPPDATA%\Lotus\standalone-lab for its settings and search history. Updates, login registration, the Explorer guardian, badge reader, AppBar reservations and native tray integration stay off. Search remains enabled. The dock defaults to edge reveal because Windows has no Explorer work-area reservation in this experiment. Disabling auto-hide can cover maximized content.

## Checking folder delegation

In a second guest console run the observer from the repository.

    .\scripts\diagnostics\observe-desktop-shell.ps1 -Seconds 60

1. Confirm ShellWindow is false and TaskbarsIncludingHidden is zero before launching Lotus.
2. Open Lotus Search with the Windows key. Enter **> files** and select **Open Files**. Lotus asks Windows to open the user profile folder through ShellExecuteEx. It does not launch an unqualified explorer.exe command.
3. Check that a folder window opens and navigation, context menus and file dialogs work. Close the window and repeat. The observer counts visible CabinetWClass windows without collecting titles or paths. A new tab may reuse a window.
4. If a shell window or taskbar appears, record the OS build and the action. This is a failed separation test even if the folder opened. The observer samples every 250 ms and can miss short transitions.
5. Try **> task manager**, switching between open apps, fullscreen, display changes, the mixer, network settings and date/time settings. Verify that no native taskbar appears. Use **> quit lotus** to return to the guest console. Restore the snapshot after testing.

## Limits

The normal Explorer-backed mode remains the default. The lab has no desktop icon host, notification-area host, native Start or calendar flyout, automatic crash relaunch or sign-in integration. The settings window still shares the ordinary control list. Explorer-only preferences are restricted when applied. An action being accepted by Windows does not establish that its UI works without Explorer. Validate that in a guest before deciding which normal-mode code can retire.
