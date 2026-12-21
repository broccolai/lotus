# Keyboard focus after native Snap

**Leave foreground ownership with Windows.** On Lotus dce6da4, neither
the [recovery placement](explorer-logon.md#independent-process-recovery)
nor [desk18ay](../windows-shell-components.md#window-events-and-hosted-apps-18-december)
identified the recipient of a subsequent character. The latter found
ForegroundStaging in the supervisor 1.9 s after Escape, after dock replacement
and portrait rotation. It did not establish that Assist showed a usable
candidate or processed Escape. A fresh recurring sign-in and an Explorer
control are still needed. No live session was used for this investigation.

## What the Windows shell does

[Native routing](../native-snap-routing.md#snap-assist) traces arrangement
through candidate filtering and the Multitasking View scheduler to XAML.
The following additional static checks use the local x64 26300.10253
twinui.pcshell.dll, version 10.0.26100.9278, SHA-256
`9F86CDEA28FAB3AB287EBC93EA70F4E9BFFFE44095B14FC29E973E48F857C00E`.
I matched RSDS to local public PDB GUID 21EBF8C7-535E-EFCF-FBA4-3869628C0C28
and DBI age 1. Use the [public record mapping](native-dock-views.md#evidence-boundary-and-reproduction)
and disassemble from the named entries. Addresses are hex RVAs.

* ForegroundStagingWindow::SetActive (231010) calls the imported
  SetForegroundWindow at 231018. A staging window inside an embedded
  controller process is consistent with Windows code taking foreground.
* GuidedSnapAssistViewController::OnLightDismiss (72EC10) calls
  SnapAssistState::SnapAssistDismissed, then tail calls DismissViewAnimated
  with option 1 at 72EC43. XamlSnapAssistViewHost::OnAppSnapped (246460)
  can also pass 1 at 246585 depending on the transition and controller.
  HostWindowActivationChanged (72E6E0) has a deactivation branch passing
  **0** at 72E71D. Losing activation to another window is a separate case.
* DismissViewAnimated (249908) tests bit 0 at 24995F. When set, after
  an indirect call, it reads a handle from [[controller+180]+90], skips
  null, and calls SetForegroundWindow at 249988 without testing the result
  before continuing. [Windows may deny this request](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setforegroundwindow).
  These bytes establish neither the handle's identity for each gesture
  nor that Escape reaches light dismissal. Measure both outcomes.

## Lotus interference checks

The [embedded controller](../../windows/native/src/desktop/host/controller.rs)
can run in the browser child or supervisor. Record the actual process roles
and PIDs. The [hook](../../windows/native/src/input/capture.rs) consults
the [switcher sequence](../../shell/core/src/input/sequence.rs) before
[desktop shortcuts](../../windows/native/src/desktop/shortcuts.rs).
Escape cancellation there requires an active Alt+Tab sequence or its
captured Escape. The desktop list has no arrows, Enter or Escape. It does
handle Win+digits, so release Win before testing picker number hints.
[Lotus focus claims](../../windows/native/src/window/interaction/focus.rs)
serve local UI and [explicit activation](../../windows/native/src/applications/activation/restore.rs).
I found no Snap completion callback requesting one. Keep switcher, menus,
search and launch actions out of the baseline. If a Lotus surface appears,
correlate its HWND and action with the transition before assigning a fix.
A delayed refocus could steal input from a deliberate switch.

## Paired guest measurement

Use only an authorized offline LOTUSLAB guest with the [ordinary marker
and account](../../scripts/diagnostics/lotus-lab/README.md#prepare).
Copy [snap-focus.ps1](../../scripts/diagnostics/lotus-lab/snap-focus.ps1)
to C:\LotusLab. Use separate clean Explorer and recurring Lotus sign-ins
on identical images, one display, same scale, keyboard layout, Snap options
and animations. Record build, shell health, orientation and work area.
Use an existing noninteractive guest launcher so no console becomes a
candidate. Example for one row in x64 Windows PowerShell 5.1 as Tester:

```powershell
$run = 'explorer-select-01' # fresh label per pair
foreach ($editor in 'B','A') {
    Start-Process -WindowStyle Hidden -FilePath "$PSHOME\powershell.exe" -ArgumentList @(
        '-NoProfile','-STA','-File','C:\LotusLab\snap-focus.ps1','-Editor',$editor,'-Run',$run
    )
}
```

Each process opens one ordinary resizable form with a multiline editor
and creates a new snap-focus-RUN-EDITOR.tsv. No hook, synthetic input,
activation request or shell configuration. Both close after about 90 s
of responsive message pumping. Capture the screen and gesture timestamps
externally. Use a fresh pair per row and wait for both to exit before reuse.

1. Click B's text area and type b, then A's and type a. Verify both
   insertions and A's caret. Leave just these two windows available.
2. Snap A with Win+Left, release all keys. Require an arranged A and a
   visible Assist candidate B. Capture the highlight. If missing, record
   that stage as unproven and stop the row. Do not send blind keys.
3. **Select** with Enter when B is highlighted. Require B arranged in
   the free region. **Cancel** in a separate row with Escape. Require
   A still arranged and B unchanged. Repeat each using a left-edge title
   drag instead of Win+Left. Compare like gestures. To reproduce desk18ay,
   isolate portrait lower-left edge entry and dock replacement separately
   from the clean baseline.
4. After dismissal and at least two seconds of stable UI, type one
   lowercase x without clicking, switching or refocusing. Capture both
   editors for another two seconds. If Assist remains visible or another
   surface could receive input, stop before typing and report the owner.
   Stop on crash, shell restart, hung UI or lost control. Restore the
   checkpoint through the operator. Do not retry a failing shell in place.

Rows use guest uptime milliseconds. Window fields are HWND/PID/TID/class.
Compare foreground and active with the form, focus with the edit child.
[GetGUIThreadInfo](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getguithreadinfo)
uses thread 0 for the foreground queue. A question mark means query failure,
a dash means null, and race means foreground changed across the read.
Samples are non-atomic, nominally every 40 ms with unchanged rows coalesced
to about 250 ms. Gaps can hide transitions. Check both logs and video.

**Pass each row only when** placement and dismissal match Explorer and
exactly one editor records a change increasing length and xCount by one,
with matching settled focus and the same recipient as Explorer. Record
the actual A/B recipient for each control. A missing control, lost trace
or ambiguous candidate leaves parity unknown. Stable staging after visible
dismissal with no insertion is a failure if the control succeeds. Repeat
a divergence on a fresh pair before attributing it to an owner.

## Keyboard layout picker gate

Win+Z remains [reserved](../native-snap.md). Do not exercise it in this
probe. Assist, arrow placement and hover each have separate evidence.
For a future owner-approved build with safe XAML startup and native shortcut
delivery, require a matching Explorer control and all of the following:

* From a focused eligible A, one shortcut opens one visible layout picker
  for A on the correct monitor. Release modifiers. Keyboard navigation must
  visibly move selection as in the control, including displayed number hints
  where offered, without launching dock items.
* Escape closes it with unchanged geometry and the next character in A.
  Reopen, commit a zone by keyboard, verify the actual arranged rectangle,
  then pass both subsequent Assist rows above without a recovery click.
* Repeat open/cancel and open/commit with B as origin. Require a responsive
  shell, no host replacement, stuck modifiers, stale overlay or lost input.
  Registration, a successful service check or surviving startup alone cannot
  satisfy these checks.
