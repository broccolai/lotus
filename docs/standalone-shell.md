# Standalone Lotus experiment

Lotus can run a dock, notification area and wallpaper on a desktop without an Explorer taskbar. Windows still handles window creation, sizing, composition and ordinary app activation. The standalone dock delegates folder windows to Windows. The ordinary Explorer-backed installation remains the default.

**Status.** A Windows 11 Pro sign-in on build 26200 started the standalone supervisor and dock without an Explorer desktop. That first trial exposed wallpaper, startup, tray and window placement gaps. The updated dock was exercised in the same session. The revised supervisor still needs a fresh sign-in, including verification of startup and return to Explorer. No Lotus installer, settings action or launcher command writes a shell policy.

## Supervised rehearsal

Build with `cargo build --locked -p lotus-app -p lotus-settings-window`. Keep `lotus-shell.exe`, `lotus.exe` and `lotus-settings.exe` together. The normal desktop already has a shell. On a separate, shell-free desktop with an independent console, run

    .\lotus-shell.exe --rehearse

This refuses an existing desktop shell or even a hidden taskbar. It will never start Explorer as a recovery action. Right-click the wallpaper and open **Lotus** for **Open Files**, **Task Manager**, **Restart Lotus** or **End rehearsal**. From another process on that desktop, `lotus-shell.exe --return` asks the host to stop. The direct `lotus.exe --standalone-shell` path is still useful for dock-only debugging and has no wallpaper or supervisor.

The host spans the virtual monitor bounds. Windows can report success from PaintDesktop while painting solid black. On first paint and after a display or wallpaper change, the host checks samples on each display. If the surface is flat or drawing failed, a worker decodes the configured local image and produces a centered Fill crop per display size. Matching displays share a buffer. The fallback currently supports one static image, without independent per-monitor images, other fit modes or live wallpaper providers.

The desktop menu uses the shell desktop folder's IContextMenu in a separate process. Folder background actions and installed extensions come from Windows. The host does not provide an Explorer icon view. Hold **Ctrl** while right-clicking to open the direct recovery menu without loading extensions.

The supervisor monitors the dock. The dock publishes readiness after its first frame. The host checks that window and its owning process once per second while the menu is closed. It allows 30 missed checks during startup or 20 consecutive misses after readiness. A requested stop gets five seconds before forced termination of that child only. Two retries are allowed. After 120 consecutive healthy checks, the failure count resets. An intentional quit ends the session. A settings restart goes through the same host and reopens Settings. A competing desktop or taskbar causes Lotus to yield.

The dock checks for loss of its own supervisor. If it disappears, the dock exits and releases the notification area. In a sign-in trial only, it asks the policy-selected launcher to recover Windows. This depends on the dock still processing messages. Keep a separate recovery path for loss of both processes.

The lab uses %LOCALAPPDATA%\Lotus\standalone-lab for settings and search history. Updates, login registration, the Explorer guardian, badge reader and AppBar reservations stay off. Rehearsals share an existing logon's work area and use edge reveal on maximized displays.

## Real sign-in behavior

Only the supervised sign-in dock reserves space. When auto-hide is off, Lotus uses the existing AppBar geometry to set a session-only Windows work area on displays with a dock. It releases its reservation when auto-hide is enabled or the dock exits normally, provided the work area still matches. A real fullscreen application remains distinct from a maximized window. Edge dragging supports halves and corners. Windows-key arrows tile, maximize, restore and minimize eligible foreground windows. Win+D and Win+E use the existing Show Desktop and Files actions. These are basic window placements. The Windows 11 hover picker, snap groups and the suggested second window are outside this implementation.

The supervisor reads Windows startup selections once after a responsive dock, never during rehearsal or on dock restarts. It reads Run registrations for the current user and machine, the machine's 32-bit Run view, and shortcuts or executables in the user and common Startup folders. It consults StartupApproved, skips disabled and unknown explicit states and excludes the ordinary Lotus executable. StartupApproved is an implementation detail. Missing entries are treated as ordinary registrations. Only local absolute EXE commands are accepted from Run. No startup preferences are written. RunOnce, packaged startup tasks and policy-specific startup processing are not replayed.

The trial's startup discovery dry run selected six ordinary entries and omitted the disabled programs and ordinary Lotus. Actual launches still need sign-in verification. Do not infer startup coverage from a process already running.

## Sign-in trial contract

The separate sign-in path requires the [per-user Custom User Interface policy](https://learn.microsoft.com/en-us/windows/client-management/mdm/policy-csp-admx-winlogon#customshell) to already point to the full launcher path, with no arguments. Only use a recoverable test account with an independent administrator and a known way to restore the previous policy. Keep the executable at a stable path outside Cargo build output. Before any trial, record the original policy and verify access to Task Manager and policy recovery.

- Run `lotus-shell.exe --arm-once` from Explorer or from a supervised Lotus session on the default desktop with a responsive dock and its own tray. It checks the policy and both companion files, then creates `next-sign-in` in the lab directory for this executable only. Check the process exit code. Zero means success.
- `lotus-shell.exe --cancel` removes that permission. It does not change policy.
- At sign-in the launcher consumes permission **before** starting the dock. Missing, mismatched, undeletable or hour-old permission means it should start Windows instead. When Lotus exits or exhausts its retries, the launcher attempts to start the system Explorer and checks for a registered desktop for up to ten seconds. It requests Task Manager if the desktop fails to appear. It skips recovery during sign-out.
- To leave a running trial, choose **Lotus ? Return to Windows** on the wallpaper or run `lotus-shell.exe --return`. If both Lotus processes are unavailable, use Ctrl+Shift+Esc or Ctrl+Alt+Delete to reach Task Manager and restore the previous policy through the independent recovery path. A folder window alone is not proof that the Windows shell is back.

**The policy persists.** One use applies to the permission file only. Restore the previous policy and verify a normal sign-in before moving, deleting or updating the launcher. If Windows cannot start the launcher, its fallback cannot run.

## Verified on a separate Win32 desktop

On Windows 11 Pro build 26200, an alternate desktop created with CreateDesktopW had no shell or taskbar. The test launched the branch executable there with a temporary local app data directory, a test profile folder, and auto-hide disabled. The lab has a separate single-instance mutex so the installed Lotus process can stay on the ordinary desktop.

Two launches produced a visible dock. Window messages addressed to the lab dock and Search invoked **> files** three times. Each opened a visible CabinetWClass window on the alternate desktop. The repeat run verified the test folder title twice and exited via **> quit**. No shell or taskbar was observed there, and the original desktop shell and taskbar handles were unchanged.

A separate run exercised the switcher with three minimized fixture windows. Calling begin, cycle and commit opened the switcher and restored one window. This used temporary instrumentation and no physical Alt+Tab. The standalone **> show desktop** command minimized eligible windows, skipped pre-minimized and non-minimizable windows, ignored a closed target, and left a newly opened window alone on restore. Quitting while the desktop was showing also restored the windows Lotus minimized.

One inactive desktop case still needs investigation. Destroying the newly activated test window before opening Search led to a roughly two-second pause inside native activation. Keeping that window alive avoided the pause. The command completed in both cases.

This checks folder delegation within one existing Windows logon. The original Explorer session was still available. A separate desktop is not a security boundary and does not prove cold sign-in, physical keyboard routing, or behavior without any Explorer shell in the session.

## Notification area

The standalone session owns one invisible, zero-size `Shell_TrayWnd` named `Lotus Notification Area`. Windows routes `Shell_NotifyIconW` calls to it. This is a compatibility endpoint, not a visible taskbar, work-area reservation or registered desktop shell. The ordinary session continues to ask Explorer for its flyout. The observer reports Lotus receivers separately using the hidden window title as a diagnostic hint.

Use **> tray** or the background apps control. Both open the same Lotus popup. The list is a snapshot taken when opened. Closed, hidden and replaced registrations cannot receive a stale row action. The registry owns copies of icon handles, rasterizes visible icons on demand and caps storage at 256 registrations. No file paths, balloon contents or icon history are stored. A desktop-local TaskbarCreated announcement lets already-running apps register again.

The private Shell32 envelope was observed on this Windows build. Registration uses the validated 1,484-byte layout. Geometry uses a separate 40-byte request. Unsupported messages and sizes are rejected. This is not a complete Explorer tray implementation. Balloon notifications, hover events, double-click gestures, elevated clients and other Windows builds remain unverified or unsupported. The receiver does not relax Windows message filtering.

Disposable client windows used the actual Shell32 API on the alternate desktop. Checks covered startup re-registration, add, duplicate rejection, modify, hide, show, delete, version negotiation, two GUIDs with the same numeric ID, keyboard selection beyond the first six rows, pointer and context callbacks, stale selection and process-window cleanup. With the receiver active, two more folder opens produced File Explorer windows and no registered shell. The Lotus settings companion also opened and closed, then the tray still accepted input.

### Application compatibility on the inactive test desktop

Right-click checks sent mouse messages to the Lotus row and inspected the client window that opened. The menu contents and actions came from each application.

- **Steam** opened a 189 by 456 SDL popup in two runs. Steam's web helper launch log confirmed both popup owner process IDs. No Steam menu item was invoked. The client was shut down separately after each run.
- **Notepad++ 8.9.4 portable** opened its own tray menu. Selecting Activate restored the editor.
- **AutoHotkey 2.0.19**, both 32-bit and 64-bit, opened its standard menu for an idle script. Selecting Open showed the script window.
- **Electron 40.10.2** delivered the raw right-click event to a disposable client. Its built-in context menu did not appear. The inactive desktop reported no foreground window and Windows denied the foreground grant. This still needs an interactive desktop check. Discord Phoenix was tested separately during the real sign-in. Its Rust tray client requires a successful Shell_NotifyIconGetRect before opening the menu. The receiver now returns the last invoked icon's screen origin and size in response to the observed two-part geometry query. Before first invocation, or for removed or hidden entries, no anchor is available. Live verification found a ten-item native menu owned by Phoenix. No menu command was selected.

Lotus asks Windows to let only the selected icon's live owner take foreground focus while the Lotus popup is still active. A denied grant does not suppress the callback. This does not bypass Windows focus policy.

## Recovery and layout checks

The supervised rehearsal handled a frozen dock UI thread, two successive crashes and a bounded stop at the third failure. A disposable tray client registered again after replacement. Killing the supervisor caused the dock to exit and release its receiver. The external return command also worked with the desktop menu open. A simulated foreign taskbar caused a clean exit without closing the foreign window. A missing dock executable ended rehearsal without launching a desktop.

In the shared-work-area rehearsal a maximized fixture on the primary monitor temporarily hid the dock. On the portrait monitor with replicas enabled, only the portrait dock hid. Restore and minimize returned the docks to their prior bounds. The host spanned the measured virtual screen. These checks used window messages and bounds, without physical keyboard or pointer input or visual inspection of wallpaper pixels.

A disposable launcher harness used real temporary permission files with simulated policy, desktop and process-launch responses. It checked arming, cancellation, expiry, path mismatch, consumption, failure fallback, shutdown and the Task Manager decision. It cannot establish what Windows actually does at sign-in.

## Checking folder delegation

Run `scripts/diagnostics/observe-desktop-shell.ps1 -Seconds 60` from a second console on the same desktop. Expect zero shell windows and Windows taskbars, one Lotus desktop host and one Lotus tray receiver in a supervised rehearsal. The observer samples every 250 ms and can miss short transitions.

Use **> files** and the **Lotus** wallpaper submenu to open the profile folder. Check navigation, context menus and file dialogs, then close and repeat. A new tab may reuse a window. Verify that the shell and taskbar stay absent. On exit the host and receiver counts should both return to zero.

## Remaining interactive checks

On the sign-in desktop, maximized Zen occupied the 2560 ? 1376 work area above the 64-pixel dock strip. A disposable window verified keyboard halves, quarter, restore, maximize-to-half placement and mouse edge snapping. In a separate host rehearsal, wallpaper pixels were present on all three monitors before and after refresh. Windows supplied the desktop menu entries and the recovery submenu was available.

Still verify fresh sign-in with the new supervisor, real startup launches, return to Explorer, physical Alt+Tab routing, fullscreen games, monitor hot-plug, sleep and resume. Test the mixer, network and time settings in that session. Keep ordinary desktop integration available.
