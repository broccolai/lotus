# Win+period and the Windows emoji picker

Leave Win+period unclaimed in Lotus. The [earlier guest experiment](../windows-shell-components.md#input-panel-investigation-19-december)
combined two requests and observed desktop exits. It did not isolate the cause.
The [controller](../../vendor/nickel-uwu/src/controller.rs) excludes the touch
keyboard experience (component 94). Registering a shortcut without a working
receiver could consume input without opening a picker.

## Explorer route on x64 26100.8875

All addresses below are image-relative. They identify observations in the
inspected binaries, never call targets for Lotus.

1. At `explorer.exe+0xdd869` Explorer reads its service provider. It passes
   the same GUID, `9516d866-ca0f-40ca-8997-efa618b50f99`, as service and
   interface to QueryService. The two constants are at 0x216440 and 0x21ac30.
   The call at 0xdd8cf uses vtable offset 0x20 with argument 1.
2. In the matching `twinui.pcshell.dll` symbols, both TouchKeyboardExperienceManager
   (0x485390) and TouchKeyboardExperienceManager2 (0x477f30) have OnShellHotKey
   immediately after GetIsSystemInputApp in the IUnknown table. Both forward to
   KeyboardHosting::TabTipAdapter::OnShellHotKey (0x49fc04). An absent adapter
   can log a failure and still return S_OK.
3. The hotkey value 1 selects internal view 2, modality 4, reason 1.
   OnShellRequestedStateChange (0x4a0564, then 0x4a02c0) checks input app
   readiness and handles caret tracking, deferred requests and display.
   Explorer passes no editor HWND. Keep focus in the original editor and
   verify the actual insertion there.

## App-facing API

Windows supports [CoreInputView.TryShow](https://learn.microsoft.com/en-us/uwp/api/windows.ui.viewmanagement.core.coreinputview.tryshow)
with [CoreInputViewKind.Emoji](https://learn.microsoft.com/en-us/uwp/api/windows.ui.viewmanagement.core.coreinputviewkind)
(public value 3). [CoreInputView](https://learn.microsoft.com/en-us/uwp/api/windows.ui.viewmanagement.core.coreinputview)
is acquired for the current view or a UIContext. Neither overload takes
the foreground window of an unrelated process.

In `Windows.UI.Core.TextInput.dll` 26100.8875, CCoreInputView::TryShowWithKind
(0xb9610) uses the current text input host or a feature-dependent notification
path with focus and capability checks. There is no direct QueryService call
to the Explorer interface here. CCoreKeyboardManager::OnInputPaneTryShowRequested
(0xa4864) raises the request event. On the shell side,
TabTipAdapter::OnInputPaneTryShowRequested (0x49ee40) checks policy, maps
public kind 3 to internal view 2 (0x49efaf), and calls the same state-change
routine at 0x49f107 with reason 5. This identifies a shared downstream
handler. It does not establish that every app request reaches it or that
another host can receive the request when component 94 is absent.

## Guest result, 19 December 2026

On a fresh offline 26100.8875 guest running `7e9b1bc` without Explorer and
with component 94 excluded, the query-only probe reached ImmersiveShell.
QueryService returned `0x80004001` (E_NOTIMPL). The external caller could
not obtain the interface in this configuration. The run stopped before any
hotkey, picker request or insertion attempt.

The desktop owner (3440) remained responsive. Its start time and those of
the supervisor (4196) and dock (672) were unchanged across the query.
The result comes from stdout in `snap-site-20261219T164233662451Z/control`
(`serial.log` and `show.log`). The child exit field was blank.

## Disposable guest check

Run [emoji-service.ps1](../../scripts/diagnostics/lotus-lab/emoji-service.ps1)
in a fresh x64 Windows PowerShell STA as the interactive LOTUSLAB tester.
Use a disposable checkpoint, unchanged component exclusions, no Explorer
process and an external 15-second timeout. Record the desktop and dock
process IDs and start times before and after each operation.

```powershell
powershell.exe -NoProfile -STA -NonInteractive -File .\emoji-service.ps1
```

The default operation asks the local ImmersiveShell server for the interface
and exits. It does not call OnShellHotKey. Stop on an unavailable provider,
failed query, timeout or process change. A failed external query alone cannot
distinguish a missing component from a publication or marshaling problem.

Only in a separately coordinated activation trial after a successful query,
focus a synthetic editor with the caret between two known characters. Launch
the same command hidden with `-EditorProcessId <pid>` from the guest controller.
The probe checks the foreground PID immediately before one request. It
cannot lock focus during the call. Check the native panel visually, select
one emoji and confirm it appears between the characters. Verify ordinary
period input and that the original desktop and dock survived. The probe
registers no keys, sends no input and performs no clipboard operations.
