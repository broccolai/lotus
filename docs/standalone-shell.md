# Standalone Lotus experiment

The experiment asks whether Windows can provide folder windows and system controls while Lotus runs without an Explorer desktop. It does not register a shell or change the system at sign-in. For full sign-in testing use a disposable Windows VM with a snapshot, an independent way to open Task Manager, and an already shell-free interactive session. A normal Windows desktop, including a default Windows Sandbox session, already has a shell.

## Verified on a separate Win32 desktop

On Windows 11 Pro build 26200, an alternate desktop created with CreateDesktopW had no shell or taskbar. The test launched the branch executable there with a temporary local app data directory, a test profile folder, and auto-hide disabled. The lab has a separate single-instance mutex so the installed Lotus process can stay on the ordinary desktop.

Two launches produced a visible dock. Window messages addressed to the lab dock and Search invoked **> files** three times. Each opened a visible CabinetWClass window on the alternate desktop. The repeat run verified the test folder title twice and exited via **> quit**. No shell or taskbar was observed there, and the original desktop shell and taskbar handles were unchanged.

A separate run exercised the switcher with three minimized fixture windows. Calling begin, cycle and commit opened the switcher and restored one window. This used temporary instrumentation and no physical Alt+Tab. The standalone **> show desktop** command minimized eligible windows, skipped pre-minimized and non-minimizable windows, ignored a closed target, and left a newly opened window alone on restore. Quitting while the desktop was showing also restored the windows Lotus minimized.

One inactive desktop case still needs investigation. Destroying the newly activated test window before opening Search led to a roughly two-second pause inside native activation. Keeping that window alive avoided the pause. The command completed in both cases.

This checks folder delegation within one existing Windows logon. The original Explorer session was still available. A separate desktop is not a security boundary and does not prove cold sign-in, physical keyboard routing, or behavior without any Explorer shell in the session.

## Notification area

The standalone session owns one invisible, zero-size `Shell_TrayWnd` named `Lotus Notification Area`. Windows routes `Shell_NotifyIconW` calls to it. This is a compatibility endpoint, not a visible taskbar, work-area reservation or registered desktop shell. The ordinary session continues to ask Explorer for its flyout. The observer reports Lotus receivers separately using the hidden window title as a diagnostic hint.

Use **> tray** or the background apps control. Both open the same Lotus popup. The list is a snapshot taken when opened. Closed, hidden and replaced registrations cannot receive a stale row action. The registry owns copies of icon handles, rasterizes visible icons on demand and caps storage at 256 registrations. No file paths, balloon contents or icon history are stored. A desktop-local TaskbarCreated announcement lets already-running apps register again.

The private Shell32 envelope was observed on this Windows build. Only the validated 1,484-byte layout is accepted. Unsupported messages and sizes are rejected. This is not a complete Explorer tray implementation. Balloon notifications, hover events, double-click gestures, icon rectangle queries, elevated clients and other Windows builds remain unverified or unsupported. The receiver does not relax Windows message filtering.

Disposable client windows used the actual Shell32 API on the alternate desktop. Checks covered startup re-registration, add, duplicate rejection, modify, hide, show, delete, version negotiation, two GUIDs with the same numeric ID, keyboard selection beyond the first six rows, pointer and context callbacks, stale selection and process-window cleanup. With the receiver active, two more folder opens produced File Explorer windows and no registered shell. The Lotus settings companion also opened and closed, then the tray still accepted input.

### Application compatibility on the inactive test desktop

Right-click checks sent mouse messages to the Lotus row and inspected the client window that opened. The menu contents and actions came from each application.

- **Steam** opened a 189 by 456 SDL popup in two runs. Steam's web helper launch log confirmed both popup owner process IDs. No Steam menu item was invoked. The client was shut down separately after each run.
- **Notepad++ 8.9.4 portable** opened its own tray menu. Selecting Activate restored the editor.
- **AutoHotkey 2.0.19**, both 32-bit and 64-bit, opened its standard menu for an idle script. Selecting Open showed the script window.
- **Electron 40.10.2** delivered the raw right-click event to a disposable client. Its built-in context menu did not appear. The inactive desktop reported no foreground window and Windows denied the foreground grant. This still needs an interactive desktop check. Discord Phoenix was not tested.

Lotus asks Windows to let only the selected icon's live owner take foreground focus while the Lotus popup is still active. A denied grant does not suppress the callback. This does not bypass Windows focus policy.

## Running the experiment

Build lotus-app and lotus-settings-window with Cargo using the locked dependencies. Keep lotus.exe and lotus-settings.exe together. No Lotus bridge DLLs are needed for this mode. Run the following in the guest from a console that stays available after Lotus exits.

    .\lotus.exe --standalone-shell

The launch guard rejects a registered desktop shell or an existing taskbar, even a hidden one. A negative check is only a snapshot. It does not prove the machine is isolated. Never run the experiment during ordinary sign-in. Launching without the flag follows the ordinary Lotus startup path.

The lab uses %LOCALAPPDATA%\Lotus\standalone-lab for its settings and search history. Updates, login registration, the Explorer guardian, badge reader, AppBar reservations and Explorer tray integration stay off. Search remains enabled. The dock defaults to edge reveal because Windows has no Explorer work-area reservation in this experiment. Disabling auto-hide can cover maximized content.

## Checking folder delegation

In a second guest console run the observer from the repository.

    .\scripts\diagnostics\observe-desktop-shell.ps1 -Seconds 60

1. Confirm ShellWindow is false and TaskbarsIncludingHidden is zero before launching Lotus.
2. Open Lotus Search with the Windows key. Enter **> files** and select **Open Files**. Lotus asks Windows to open the user profile folder through ShellExecuteEx. It does not launch an unqualified explorer.exe command.
3. Check that a folder window opens and navigation, context menus and file dialogs work. Close the window and repeat. The observer counts visible CabinetWClass windows without collecting titles or paths. A new tab may reuse a window.
4. Expect one LotusTrayReceivers entry while the lab runs and zero when it exits. If a shell window or another taskbar appears, record the OS build and the action. This is a failed separation test even if the folder opened. The observer samples every 250 ms and can miss short transitions.
5. Try **> task manager**, switching between open apps, fullscreen, display changes, the mixer, network settings and date/time settings. Verify that no native taskbar appears. Use **> quit lotus** to return to the guest console. Restore the snapshot after testing.

## Limits

The normal Explorer-backed mode remains the default. The lab has no desktop icon host, native Start or calendar flyout, automatic crash relaunch or sign-in integration. Settings receives the desktop mode and omits sign-in, taskbar replacement, badges, update channel, initial setup and Explorer recovery in the lab. The required Search switches are omitted too. The host independently enforces the standalone restrictions on Apply. An action being accepted by Windows does not establish that its UI works without Explorer. Validate that in a guest before deciding which normal-mode code can retire.
