# Application Manager in Lotus

**Keep the workaround for recurring native Snap.** At Lotus v2 `dce6da4`
(pre.10), the embedded host requires the band redirect to install. Windows
Snap needs a working view service, which in turn requires Immersive Application
Manager (IAM). No evidence shows that Snap itself requests the redirected band,
or that every feature in the same process needs IAM.

## Explorer and the 26H2 evidence

On 21 December 2026 the local SHA-256s of Explorer, Taskbar and PC shell
matched the [26300.10253 image and symbol record](research/native-dock-views.md#evidence-boundary-and-reproduction).
[Explorer starts the immersive shell](research/native-dock-views.md#what-explorer-consumes)
(`CTray` at 0x101460 → 0x85888). Taskbar.dll queries the view collection
at 0x2262e. These are static paths, without a runtime component inventory.

In [PC shell 26100.9278](research/native-dock-views.md#how-windows-builds-and-consults-views),
Snap checks the collection query (0x6146c3–0x6146f9), Application View Manager
checks the IAM query (0x338101–0x338138), and IAM references the collection
(0x57572). These are subscription dependencies, not a startup order.
The [older sited comparison](native-snap.md#full-guest-comparison-on-17-december)
got Snap completion to S_OK while the view manager still failed with
E_NOINTERFACE on IAM. The [band denial](#historical-direct-start-diagnosis-16-december)
and the UI trials below concern older binaries. Neither the denial nor a
successful unmodified IAM start was reproduced here on 26H2.

## What starts today

1. [Session::begin](../shell/app/src/supervisor/session.rs) distinguishes recurring
   native sign-in from browser-only, wallpaper and one-use trial modes. The
   [ordinary daily claim](../shell/app/src/supervisor/permission.rs#L182) can
   select a browser without immersive services. In recurring mode the
   [Shell32 desktop child](../windows/native/src/desktop/host/desktop_view.rs)
   starts the [controller](../windows/native/src/desktop/host/controller.rs)
   on a dedicated STA while the browser pumps messages. The
   [supervisor](../windows/native/src/desktop/host/view_process.rs) allows 45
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
   symbol-checked Create and Start. Windows selects components. The embedded host
   excludes touch keyboard UI, restored in `0bebae2` after the
   [unfiltered experiment](windows-shell-components.md#input-panel-investigation-19-december).
   It also skips the optional Game Bar view listener after two pre.9 faults
   in its window teardown path. Both exclusions are independent of IAM. Neither the old
   [trial list](../windows/native/src/desktop/host/native_trial/selection.rs)
   nor the static catalogue enumerates what actually started at sign-in.
4. The [dock](../windows/native/src/desktop/notification_area.rs)
   [forwards window events](../windows/native/src/desktop/host.rs) to
   the controller receiver in the shell owner's process. The host can signal
   readiness even when its lifecycle route is unavailable. The subsequent
   [external check](../windows/native/src/desktop/host/native_trial.rs)
   compares monitor counts and validates capture item sizes. Neither signal
   establishes working views, event delivery or Snap.

## Removal checklist

Numbers identify [historical catalogue slots](windows-shell-components.md#reading-the-historical-inventory).
**Causal** means a checked dependency or a controlled difference at the named
step. **Indirect** means a consumer relies on that path without an IAM-only UI
comparison. **Independent** applies only to the operation named. **Untested**
means the IAM requirement remains unresolved.

| Operation | Dependency and strongest evidence | What to verify without the workaround |
| --- | --- | --- |
| Embedded startup and Windows views | **Causal.** [Host startup](../vendor/nickel-uwu/src/host.rs#L388) aborts on redirect installation failure. View Manager (6) checks IAM (4) as above. These are separate failure points. | Confirm the intended owner starts without the redirect, subscribes and supplies populated views. |
| Windows focus and lifecycle | **Indirect.** [Forwarding](../windows/native/src/desktop/host.rs#L233) feeds the [controller pump](../vendor/nickel-uwu/src/host.rs#L526). [GetViewInFocus](research/native-dock-views.md#snapshot-identity-liveness-and-focus) reads maintained state. A foreground HWND or successful post cannot prove it changed. | Alternate focus between two windows, resolve each by HWND, close and check invalidation. Repeat with new windows after dock restart. |
| Edge, top layouts, arrows and Assist | **Indirect through 44 → 6 → 4.** [Window Management Events (10) and Multitasking View (80)](native-snap-tree.md#evidence-and-remaining-uncertainty) also use views. [Early rectangle calculation](native-snap-routing.md) cannot supply Assist candidates. | Commit side and top placements, select a second candidate, check focus and both bounds. Repeat arrow placement in portrait and across mixed DPI. |
| Hosted Settings and packaged windows | **Indirect for view repair.** [IAM handles hosted view creation](research/native-dock-views.md#creation-removal-and-changes). [AutoPresent](../vendor/nickel-uwu/src/auto_present.rs#L620) conditionally [looks up a view by app ID](../vendor/nickel-uwu/src/auto_present.rs#L114). [desk18al](windows-shell-components.md#window-events-and-hosted-apps-18-december) isolated presenter loss with IAM present. It did not isolate IAM. | Open Home and Display, navigate, minimize, restore, close and reopen. Require changed content and input after a second launch. |
| Monitor discovery and snipping | **Independent in the [six-service trial](windows-shell-components.md#what-ran-on-16-december)** for monitor metadata. [Selection and save were reported separately](windows-shell-components.md#historical-decision-for-windows-11-25h2-build-262008875). [URI dispatch](../windows/native/src/desktop/command.rs#L37) and [item sizes](../windows/native/src/desktop/host/native_trial.rs#L149) do not verify pixels. | Select and save on each display, inspect pixels, then test paste separately. |
| Delayed image paste | **Independent of IAM, causal for broker 21 in the [paired fixture](native-clipboard.md#paired-sign-in-trials-on-261008875).** Post-exit delivery changed from 0/3 to 3/3. The embedded [extra publication flag](../vendor/nickel-uwu/src/host.rs#L282) is off. That says nothing about Windows selection. | Preserve broker delivery and paste a real snip after producer exit. Flush success is insufficient. |
| Icons, wallpaper and acrylic | **Independent.** [Shell32 browser dispatch](windows-shell-components.md#desktop-view-and-wallpaper) worked without a controller. [BrowserOnly and wallpaper](../shell/app/src/supervisor/session.rs#L72) can run the material helper. | Check redraw, icon persistence, work area and effective material after restart. |
| Lotus dock, switcher, tray, search and startup dispatch | **Independent at the Lotus boundary.** [Tracking and foreground](research/native-dock-views.md#what-lotus-actually-owns), [tray callbacks](../windows/native/src/desktop/notification_area.rs) and [startup dispatch](../shell/app/src/supervisor/session.rs#L166) have separate owners. Hosted targets still need presentation. | Verify focus, restore, menu callbacks and single startup delivery with usable windows. |
| Native switching, volume/network panels, banners, emoji and clipboard history | **Untested for IAM necessity.** [Flyout routing](../windows/native/src/desktop/host.rs#L228) compares owned windows. [Full-host results](windows-shell-components.md#embedded-desktop-checks) vary by feature. Win+V is separate from image transfer. | Score visible UI and completed action separately for each. Do not infer parity from readiness. |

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

**The advice to omit slot 4 applied to the unmodified direct-start trial.** The recurring host changes the window request before Windows evaluates it. On the inspected Windows 11 Pro 25H2 build (26200.8875), Microsoft's Immersive Application Manager creates a window in Z-order band 12. Windows denies that request for an ordinary Lotus process, including one that owns the desktop shell window. The failing API on this path is `USER32!CreateWindowInBand`. Changing the order of the [trial components](../windows/native/src/desktop/host/native_trial/selection.rs), waiting for monitors or moving to the input desktop cannot supply the required process identity.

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
- **A separate Microsoft host worth evaluating on an eligible edition** is [Shell Launcher v2](https://learn.microsoft.com/en-us/windows/configuration/shell-launcher/). Microsoft lists Enterprise, Education and IoT Enterprise families. Pro is excluded. In the December 16 `CustomShellHost.exe`, `ShellObject::RunShellToCompletion` (`0x16704`) has a path that creates desktop and taskman windows, calls `CreateImmersiveShell` (`0x14f48`), starts the resulting controller (`0x16b4a`) and conditionally creates a tray window. The [built-in table](windows-shell-components.md#evidence-and-refresh-procedure) gives slots 4, 6, 44 and 80 zero scenario exclusion masks and no per-entry predicates. Configuration and profile filtering can still change the set. This is evidence for a Microsoft-owned initialization path, **no proof of Snap UI in that mode**. Lotus would need to run as the managed application and avoid taking over the host's desktop, controller or input. File presence alone does not establish support.

## When to revisit removal

Keep future dock and switcher features on Lotus window identities where possible.
Treat Windows Snap groups, workspace-aware filtering and hosted-app recovery as
separate capabilities requiring evidence before adding new view dependencies.
Do not infer their availability from controller readiness or add a second
arrangement or switching implementation.

Review two changes separately. To remove just the redirect, require matching
image evidence and a clean standalone start with IAM still selected, without
any band substitution. Account for other callers of the same import. To remove
IAM from Lotus, first identify who supplies views, event delivery and Assist.
Changing the trial list or disabling AutoPresent proves neither case. Keep
monitor and broker services in the comparison so their loss is attributable.

If an eligible Microsoft host becomes a deployment option, establish that
it alone supplies the session services. For either change, compare the matrix
against the existing host on the target build. Record binaries, component
selection, redirect status and visible outcomes. Require working native Snap
and Assist, no loss of existing workflows, clean shutdown and a second native
sign-in with the same ownership model. Score [Win+Z](native-snap.md), hover,
group restore and previously unverified panels separately. Keep the current
build checks and behavior until those removal criteria are met.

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
