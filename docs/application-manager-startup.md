# Application Manager in Lotus

**Keep the existing workaround for recurring native sign-in on Windows 11 Pro.**
At `769bc91` there is no demonstrated, supported way for Lotus to retain Windows
edge Snap and Snap Assist in a standalone session without it. The narrowest
future exit is a Windows-owned host that supplies working views and arrangement
without Lotus starting the private controller. No such Pro configuration was
identified under the standalone constraint. This is a source and documentation
review on 19 December 2026. No new session was run.

## What starts today

1. [Session::begin](../crates/lotus-app/src/shell/session.rs) distinguishes recurring
   native sign-in from wallpaper mode and the one-use trial. Normally the
   [Shell32 desktop child](../crates/lotus-windows/src/desktop/host/desktop_view.rs)
   starts the [controller](../crates/lotus-windows/src/desktop/host/controller.rs)
   on a dedicated STA while the browser pumps messages. The
   [supervisor](../crates/lotus-windows/src/desktop/host/view_process.rs) allows 45
   seconds for readiness. If the child cannot establish ownership, the supervisor
   can host the same embedded stack locally with a 40-second startup wait.
   Moving between these owners does not remove the dependency.
2. Both routes verify the Windows build and call
   [run_embedded_host](../vendor/nickel-uwu/src/host.rs). It reserves Win+Z,
   enables automatic presentation and requires the [process-local band
   adaptation](../vendor/nickel-uwu/src/fallback_band1.rs) before controller
   startup. Installation failure aborts this startup. The guard stays with the
   controller through the message loop. It changes band 12 requests through
   the affected PC shell import to band 1. Its condition checks the band alone,
   so the diagnosed IAM fallback window is not necessarily its only caller.
3. The [builder and controller](../vendor/nickel-uwu/src/controller.rs) use
   symbol-checked Create and Start. Windows selects components with one Lotus
   exclusion for touch keyboard UI, restored in `0bebae2` after the
   [unfiltered experiment](windows-shell-components.md#input-panel-investigation-19-december).
   That exclusion and the IAM adaptation are separate. Neither the old
   [trial list](../crates/lotus-windows/src/desktop/host/native_trial/selection.rs)
   nor the static catalogue enumerates what actually started at sign-in.
4. The [dock](../crates/lotus-windows/src/desktop/notification_area.rs)
   [forwards window events](../crates/lotus-windows/src/desktop/host.rs) to
   the controller receiver in the shell owner's process. The host can signal
   readiness even when its lifecycle route is unavailable. The subsequent
   [external check](../crates/lotus-windows/src/desktop/host/native_trial.rs)
   compares monitor counts and validates capture item sizes. Neither signal
   establishes working views, event delivery or Snap.

## Removal checklist

Slot numbers refer to the [Windows catalogue](windows-shell-components.md#reading-the-inventory).
Slot 4 is Immersive Application Manager (IAM). Slot 6 is Application View
Manager. Removing the adaptation while leaving IAM selected risks startup
failure. Omitting IAM instead leaves consumers without its services.

| Capability | Dependency and evidence | Remaining uncertainty |
| --- | --- | --- |
| Windows edge Snap and Assist | **Required on the known path.** [Snap 44 uses 6](native-snap-tree.md). In the limited probe, 6 failed its IAM lookup even when 44 completed initialization. Classic Window Manager and immersive notifications also come from 4. Window Management Events (10) uses views for dispatch and Multitasking View (80) uses them for Assist. | The first drag event can carry an HWND. That does not supply live candidates or the Assist scheduler. No independent end-to-end route was demonstrated. |
| Settings and hosted app windows | **Conditional view consumer.** [AutoPresent](../vendor/nickel-uwu/src/auto_present.rs) queries the Windows view collection by app identity to uncloak an unambiguous hidden frame or client. The explicit IAM frame-pool probe in the host is diagnostic. [Disabling the presenter](windows-shell-components.md#window-events-and-hosted-apps-18-december) left a splash screen. | The presenter comparison did not isolate slot 4. A process start or successful URI launch cannot prove visible, interactive content or restore. |
| Dock, Lotus switcher, search and startup dispatch | [Lotus ApplicationView](../crates/lotus-app/src/app/applications.rs) is a local model over [tracked windows](../crates/lotus-windows/src/window_tracker/enumeration.rs). These operations have no identified direct IAM requirement. | A launched app can still need presentation. The tracker cannot supply the Windows view contract. |
| Volume and network | [Routing](../crates/lotus-app/src/app/modules/desktop.rs) uses shell ownership. [Quick Settings opened](windows-shell-components.md#embedded-desktop-checks) with the full host. | The shell HWND says nothing about IAM availability. Panel dependence is unknown. Notification banners and input panels remain unproven. |
| Desktop icons and native wallpaper | [Shell32 worked without the controller](windows-shell-components.md#desktop-view-and-wallpaper) in the guest when the browser received shell messages. | Preserve browser dispatch independently of controller ownership. |
| Snipping, image paste, acrylic, Lotus wallpaper and tray callbacks | Earlier configurations supported these without IAM. [Delayed image delivery](native-clipboard.md) has its own broker. | Keep the broker and tray event path when comparing hosts. Clipboard history is a separate workflow. |

## What the embedded host adds

The following observations came from disposable Windows 11 build 26100.8875 sessions. The host changed as a unit, so these comparisons cannot isolate slot 4 alone.

| Workflow | Observed behavior | Limit |
| --- | --- | --- |
| Packaged app presentation | On the earlier seven-service shell, Settings started a process without a usable window. With the embedded host, Home appeared within a second. The fixture minimized, restored and closed it, reopened Display via `ms-settings:display` and closed it again. | The first frame had caption and sizing issues. A successful launch request alone cannot establish that an app became usable. |
| Window identity and focus | Windows returned matching views for two foreground windows as focus changed. The old view lookup stopped resolving after close. | Lotus still uses its own tracker for the dock and switcher. |
| Window arrangement | Dragging to the top displayed Windows layouts. Snap Assist accepted a second window and both remained arranged. | [Win+Z stays disabled](native-snap.md). These results do not establish hover picker support. |

These observations supersede the early probe's lack of UI evidence for the
combined host. They do not establish the exact component set or verify every
later revision. See the [edge drag and rotation results](windows-shell-components.md#embedded-desktop-checks)
for the separate guest checks.

## Historical direct-start diagnosis, 16 December

**The advice to omit slot 4 applied to the unmodified direct-start trial.** The recurring host changes the window request before Windows evaluates it. On the inspected Windows 11 Pro 25H2 build (26200.8875), Microsoft's Immersive Application Manager creates a window in Z-order band 12. Windows denies that request for an ordinary Lotus process, including one that owns the desktop shell window. The failing API on this path is `USER32!CreateWindowInBand`. Changing the order of the [trial components](../crates/lotus-windows/src/desktop/host/native_trial/selection.rs), waiting for monitors or moving to the input desktop cannot supply the required process identity.

This is a **static diagnosis** of the installed code and the reported `appmanager.cpp:4999`, `0x80070005` record. The record was shared and undated. There is no matching stack or timestamp tying it to the [earlier sign-in failure](standalone-shell.md#earlier-controller-trials). The disposable probe's exit code alone cannot identify a component. No failing class was retried.

## Where the denial originates

All addresses below are x64 RVAs for this build, for offline inspection only. The first four steps are in `twinui.pcshell.dll`.

1. **Construction.** The Application Manager factory at `0x588b0` reaches `CApplicationManager::RuntimeClassInitialize` at `0x57474`. There is a real ordering requirement. `InitializePrivilegedOperationsForIam` at `0x96a78` needs the in-process Privileged Operations Service (slot 0). An absent instance gives `E_FAIL` at an earlier check (line 4893). `InitApartmentId` and creation of `ApplicationManager_DesktopShellWindow` follow. That window requests band **1** at `0x5764f`.
2. **Failure site.** `_InitializeIAMSubcomponents` calls `CFallbackWindow::s_CreateInstance` at `0x57d29`. Its failed HRESULT reaches `CCriticalFailureHandler::HandleFailure` at `0x57d6a` with source line `0x1387` (4999). This covers the whole factory. Setting the site has a separate check at line 5002. Classic Window Manager creation (`0x57eae`) and IAM service registration (`0x57b41` in the caller, after the subroutine returns) come later. This explains why the [Snap diagnostic](native-snap.md) cannot satisfy the view manager's IAM query by subscribing Snap first.
3. **Window request.** Follow `s_CreateInstance` (`0x2b6f44`) through WRL `MakeAndInitialize` (`0x5a428`) to `CFallbackWindow::RuntimeClassInitialize` (`0x59bbc`). It supplies `ApplicationManager_ImmersiveShellWindow` and band **12** (`0x0c`) to the same `CIAMSpecialWindowBase::InitializeSpecialWindow` helper used for band 1. The helper calls `RegisterClassExW` without checking its return, then `CreateWindowInBand` at `0x59dd7`. A null HWND leads directly to `ResultFromKnownLastError` at `0x2be54`. Win32 error 5 becomes `0x80070005`.
4. **Other possible HRESULT.** Only a successful HWND reaches the checked virtual call at `0x59c57`. The presentation interface stored by `CApplicationManager::InitializePrivilegedOperations` at `0x6dd79` maps to `CPrivilegedPresentationOperations::SetShellCloak` (vtable `0x7527a0`, method `0x13df10`). It returns the result of `DwmSetWindowAttribute` for [DWMWA_CLOAK](https://learn.microsoft.com/en-us/windows/win32/api/dwmapi/ne-dwmapi-dwmwindowattribute) with false. This cannot explain a rejected band request. `SetPropW` and `ShowWindow` results are ignored and a subsequent holographic factory error is logged separately.
5. **Windows enforcement.** `user32!CreateWindowInBand` (`0x2c6d0`) forwards the band through `CreateWindowInternal` and `VerNtUserCreateWindowEx` to `NtUserCreateWindowEx`. In `win32kfull!xxxCreateWindowEx`, band 12 passes the general `IsValidBand` list. For this unowned popup, `IsValidBandForProcess` (`0x2af2a8`, called at `0x38bbd`) admits 12 only through `IsImmersiveBroker`. Both nonbroker branches exclude 12. Rejection sets error 5 at `0x38bc6` via `UserSetLastError` and returns null. The separate desktop access check for `DESKTOP_CREATEWINDOW` comes later at `0x38c8f`.

### Why owning the desktop is insufficient

`win32kbase!IsImmersiveBroker` (`0xc5a70`) checks USER's process classification and special system process identities (DWM and CSRSS). The latter comparisons match `UserIsCurrentProcessDwm` and `UserGetCSRSSProcess`. The classification is established in `xxxUserProcessInitCallout` through `UserProcessImmersiveType` and `xxxInitProcessInfo` / `SetProcessType`. The image and token checks run during process initialization. The local debug and release `lotus-shell.exe` files (SHA-256 prefixes `ca758415d8c2b3be` and `c670344c0ba8965f`) both lack the image section checked on the broker branch. These are build samples, with no claim that either is the exact earlier crash image. Loading a Microsoft DLL does not change the host executable.

`win32kfull!RegisterShell` (`0x2bb82c`) records a desktop's shell process. `win32kbase!IsShellProcess` (`0x122470`) checks that separate association. Registration does not grant broker identity. This reconciles the earlier success of slot 0 in a shell-owning probe with slot 4 failing in that same role. The band check has no dependency on monitor count, foreground state, input desktop name or a later service subscription.

### Why the process can disappear

The SDK's `sherrors.h` calls `0x80270233` `IMSC_E_SHELL_COMPONENT_STARTUP_FAILURE`. The PC shell handler at `0x6a8fe8` checks for a previous matching failure. Its fatal path records the failure and calls `_RaiseFailFastException` (`0x6a93b4`). The exception code comes from `0x905728` (`0x80270233`) and its first parameter carries the underlying HRESULT. A repeated failure can take a different path returning `0x8027ffff`. Neither a different repeat result nor a COM error handler makes retry safe. [RaiseFailFastException](https://learn.microsoft.com/en-us/windows/win32/api/errhandlingapi/nf-errhandlingapi-raisefailfastexception) can terminate the entire supervisor.

## Supported choices for actual Microsoft Snap

- **Pro.** [Custom User Interface policy](https://learn.microsoft.com/en-us/windows/client-management/mdm/policy-csp-admx-winlogon#customshell)
  selects the sign-in program. It documents no broker identity or shell service
  startup contract. [Snap layout guidance](https://learn.microsoft.com/en-us/windows/apps/desktop/modernize/ui/apply-snap-layout-menu)
  covers participation by an application window, including maximize-button hit
  testing. It provides no session host for edge gestures or Assist. An Explorer
  session falls outside the standalone requirement.
- **A separate Microsoft host worth evaluating on an eligible edition** is [Shell Launcher v2](https://learn.microsoft.com/en-us/windows/configuration/shell-launcher/). Microsoft lists Enterprise, Education and IoT Enterprise families. Pro is excluded. In the installed `CustomShellHost.exe`, `ShellObject::RunShellToCompletion` (`0x16704`) has a path that creates desktop and taskman windows, calls `CreateImmersiveShell` (`0x14f48`), starts the resulting controller (`0x16b4a`) and conditionally creates a tray window. The [built-in table](windows-shell-components.md#evidence-and-refresh-procedure) gives slots 4, 6, 44 and 80 zero scenario exclusion masks and no per-entry predicates. Configuration and profile filtering can still change the set. This is evidence for a Microsoft-owned initialization path, **no proof of Snap UI in that mode**. Lotus would need to run as the managed application and avoid taking over the host's desktop, controller or input. File presence alone does not establish support.

## When to revisit removal

Keep future dock and switcher features on Lotus window identities where possible.
Treat Windows Snap groups, workspace-aware filtering and hosted-app recovery as
separate capabilities requiring evidence before adding new view dependencies.
Do not infer their availability from controller readiness or add a second
arrangement or switching implementation.

If an eligible Microsoft host becomes a deployment option, first establish
that it alone supplies the session services. With Lotus acting as the managed
app, require an ordinary resizable window to arrange on a side drag, a top
layout to commit, and Assist to offer and place a second window. Verify focus,
both bounds and continued operation after dock replacement. Check Settings
launch, input, minimize, restore and reopen, then desktop, tray, clipboard and
flyouts. Keep Lotus switching and the [Win+Z reservation](native-snap.md)
as explicit product considerations. Hover and group restore are separate
claims. Until the required workflows pass without the adaptation, retain
the build checks and existing behavior.

## Verification and limits

On 16 December 2026 a disposable process created a uniquely named inactive desktop with read, write and [create-window rights](https://learn.microsoft.com/en-us/windows/win32/winstation/desktop-security-and-access-rights). A fresh worker used [SetThreadDesktop](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setthreaddesktop) and verified the desktop name before creating any window. [CreateWindowExW](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-createwindowexw) succeeded with the standard STATIC class, no owner, zero size and the same popup, no-activate and no-redirection styles. The HWND was hidden and belonged to that thread. Initial cleanup returned `ERROR_BUSY` after window destruction. A repeat explicitly restored thread associations and verified both destruction and [desktop closure](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-closedesktop). This controls for ordinary popup creation in isolation only. It cannot measure the earlier probe's rights or exercise band 12. No desktop was switched into view, no private API was invoked and no shell service or hook was started.

Match each installed image's CodeView identifier to the GUID and age in its [Microsoft public symbols](https://learn.microsoft.com/en-us/windows-hardware/drivers/debugger/microsoft-public-symbols) before following these branches. All five files reported 10.0.26100.8875. Recheck after servicing. The keys and RVAs are evidence, never runtime entry points.

| Image | PDB key | SHA-256 |
| --- | --- | --- |
| twinui.pcshell.dll | `06D692620003180BB9EE4DE2222CB6CF1` | `72D8178D3F27C65B7365EC23ECDAAB80DE6F6D3B70B36B4048344DB7050B9506` |
| user32.dll | `1622FA8BA268948EAB8F7DEE3DF9DF581` | `6FCD82185566DB70CA0A7BC5CF08FBE448D407928990FD58EEC32C06B240B1BC` |
| win32kfull.sys | `46D014748B6F4F7316B6D630CC02A5391` | `DFE1B9F1448713ADACA72913A580A14D1C4B7D1AA00971C79BB548EBDC30344E` |
| win32kbase.sys | `99EC4C04DD8DB69374A0773B6E05CA271` | `AE1E883D42407C1F610795B8CCDFC9C01547FEF736182E22EB8A7664D0F413F0` |
| CustomShellHost.exe | `57ECB9B8B1C5A92B5F084D02FBA847131` | `8D247741A13BBAD797C440770D0A167258154EEF68A6B48BE6753528F42F9DFB` |
