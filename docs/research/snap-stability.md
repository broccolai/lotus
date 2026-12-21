# Native Snap picker stability

21 December 2026 · Lotus v2 pre.10 · base `dce6da4` · Windows 11 x64 26300.10253

**Keep the embedded Win+Z reservation. No production change.** The narrowest
supported way found to avoid both pointer routes is an optional Windows
preference change for an affected user. Under **Settings → System →
Multitasking → Snap windows**, leave Snap windows and suggestions for
what to snap next enabled. Clear only these two options:

- Show snap layouts when I hover over a window's maximize button
- Show snap layouts when I drag a window to the top of my screen

This removes both layout choosers, including top-bar layout selection on
portrait displays. It leaves edge placement, keyboard rows and ordinary
Snap Assist as separate paths to verify. The preferences follow the user
into Explorer. Record their original values for restoration. Lotus should
never silently write them. No preferences were changed in this investigation.

[Microsoft's Snap guide](https://support.microsoft.com/en-us/windows/experience/snap-your-windows)
describes these controls and the distinction between the flyout, bar and
Assist. In Explorer, hovering **restore** also qualifies. Windows uses the
[HTMAXBUTTON hit test](https://learn.microsoft.com/en-us/windows/apps/desktop/modernize/apply-snap-layout-menu)
for both caption states, including compatible custom title bars.

## What failed

The supplied second-PC dump placed `0xC0000409` (parameter 7) in
`SnapFlyoutInstance::Initialize` → `XamlExplorerHostWindow` construction.
It identifies a failing stage, not the initiating gesture. The local
DesktopWindowXamlSource popup and matching exit code have no matching
stack yet. Keep these incidents separate. The [earlier guest Win+Z
failure](../native-snap.md) justifies retaining the guard.

I checked the local System32 `twinui.pcshell.dll` (10.0.26100.9278,
SHA-256 `9F86CDEA28FAB3AB287EBC93EA70F4E9BFFFE44095B14FC29E973E48F857C00E`)
against cached public symbols (PE CodeView GUID and DBI age matched
`21EBF8C7535EEFCFFBA43869628C0C281`). Below are hexadecimal RVAs from
offline x64 disassembly and direct call references. The [older routing
study](../native-snap-routing.md) used another image. Neither set of
addresses should be applied to a remote dump without matching its image.

## Routes to the same instance

| Input or notification | Local PC shell evidence |
| --- | --- |
| Win+Z | `OnMessage` calls `ToggleSnapFlyout` at `231b9c`. Its open branch can call `ShowFlyoutAsync` at `61507e`. |
| Maximize or restore hover | `OnHitTestPartNotifyEvent` tests the flyout flag at `d069b` and hit-test 9 at `d06a4`. After eligibility checks it calls the same `ShowFlyoutAsync` at `d077f`. No hotkey is required. |
| Drag notification | `OnDragSizeInfoEvent` checks event value 2, the bar flag (`611316`) and `CanSnapWindow`, then calls `ShowSnapBarAsync` at `611372`. This branch has no top-edge coordinate test before dispatch. A visible bar is a poor proxy for whether work started. |
| Arrangement rectangle request | `OnGetWindowArrangementRects` checks the bar flag at `248258` before `ShowSnapBarOnMonitorAsync` at `248272`. `ShowSnapBarOnMonitor` can call `InternalShowBar` at `624f89`. |

`InternalShowFlyout` and `InternalShowBar` each have calls to
`StartXamlExplorerHostThread` (`1b2883`, `6241fa`) and
`CreateSnapFlyoutInstanceAsync` (`1b2a28`, `624242`). Separate windows
can share construction code. Async dispatch and instance reuse prevent
inferring a unique gesture from a constructor frame.

One branch of `SnapFlyoutInstance::Initialize` calls the implementation
constructor at `bfb83`. In this local image the import at `c094e` resolves
to `CreateWindowInBand` (IAT `9cf9b8`), distinct from the nearby
`CreateWindowInBandEx` slot (`9cf9a8`). The constructor tests the field at
`+28` and can call `FailFast_Unexpected` at `c097e` **before** constructing
`DesktopWindowXamlSource` at `c09ed`. The check alone gives no underlying
Win32 error. Do not infer an XAML attachment failure from a window title.

## Why both switches matter

`CShellSnapComponent::OnSettingChanged` handles IDs 11 and 12 at `2601a7`.
It rereads both settings (`IsSnapFlyoutSettingEnabled` at `2311e4`,
`IsSnapBarSettingEnabled` at `23427c`). Either true permits initialization
of a missing host at `260216`. Both false bypass initialization and request
shutdown of an existing host at `2601ec`. This is a lifecycle decision,
not a guarantee that pending asynchronous work has drained.

- The bar-off branch at `24825f` rejoins rectangle processing at `248277`.
  Region calculation remains reachable (`24831a`, `2484db`). Keyboard
  `DetermineRectForSnapAction` still has row calculations at `620337` and
  `62038a`.
- In `OnWindowArrangementEvent`, bar-off skips the picker-specific region
  query (`1d33cf`) for the ordinary arranged-view dispatch (`1d3488`).
  It also skips suggested positions from the bar (`1d34c7`). Assist has
  its own candidate collection (`61a710`), guided control show (`61a8b4`)
  and `XamlSnapAssistViewHost::Show` → `CreateSnapAssistControl` (`1b2e7`).
  This preserves a route to suggestions without proving they render.

[The embedded host](../../vendor/nickel-uwu/src/host.rs) reserves Win+Z
before startup and consumes its own thread hotkey. The pointer routes
arrive through Windows arrangement callbacks. Filtering more keyboard
messages cannot cover them. No supported per-host equivalent of the two
preferences was identified. Suppressing arrangement delivery would also
risk the rectangle and completion paths above.

## Verification boundary

Static evidence only. For a future authorized guest check, start with
both picker options already off, Snap and suggestions on, and a fresh
session on the matched build. Use two eligible resizable windows. Check
maximize and restore hover, then drag to a side and verify a native
preview, arranged state and a selectable Assist candidate. On a portrait
display verify Win+Alt+Up and Down produce the corresponding half-height
placements. Check that a top drag shows no layout bar and Win+Z stays
reserved. Record host continuity throughout, since supervisor replacement
can conceal a failure. Stop on a popup, host exit, replacement or input
loss. Do not enable the suspect paths to provoke a crash. Missing portrait
hardware or candidates leaves that result unknown.
