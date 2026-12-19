# Sign-in startup after the first-frame changes

19 December 2026 · Lotus `e0ae3e40b6ee78b21a4e4dfb0eccfeccd6103bbe` · x64 Windows 10.0.26100.8875

Follow-up implementation and guest results are in the [Explorer sign-in inventory](explorer-logon.md). This report describes the earlier revision.

## What to do first

Keep the responsive-frame gate and independent packaged worker. The two available
daily log samples both got four classic requests and one packaged request accepted.
Neither shows a failed request or proves that every intended app started. The most
useful next change is to explain the **two exclusions** and time each phase of the
batch. Do that before adding sources, changing order or introducing a delay.

The strongest new parity findings are the two policy Run rows, the separate late
user RunOnce pass, and separate Explorer bookkeeping for Run and Startup folders.
The most consequential duplicate risk is handing a partially or fully dispatched
logon back to Explorer. Lotus protects against another Lotus supervisor only.
No duplicate process or specific missing daily app was demonstrated here.

This is a read-only comparison of source, installed files and existing logs. No
live registrations, processes or desktop state were queried. No builds, launches,
guest trials or configuration changes. All checks proposed below remain unrun.

## Evidence and limits

* Installed `C:\Windows\explorer.exe`, SHA-256
  `80B21E6F70524EFD84037A4EDA479DDC4BC55C0D6C1A33439B85A554E740F30C`.
  LLVM 23.1.6 disassembly and public symbols from
  `%TEMP%\LotusStartupSymbols\explorer.pdb`. PE RSDS and PDB GUID
  `EE2147B7-59D5-A1FC-2883-04091869502A`, PE age 1, DBI stream age 1,
  PDB information stream age 2. Cross-checked call destinations, strings and
  descriptor operands in the image. All addresses below are hexadecimal RVAs
  relative to image base 0x140000000, useful only for this image.
* [Earlier trace](../explorer-parity.md#trace-notes) supplies the Userinit
  delegation finding and guest timing. [Standalone contract](../standalone-shell.md)
  describes the intentional launch restrictions. The [18 December guest
  inventory](../windows-shell-components.md) explicitly suppressed startup apps.
  Its desktop results cannot establish startup parity.
* Local rotating log `%LOCALAPPDATA%\Lotus\logs\lotus.log`, version 1.3.0.
  Use timestamps and PIDs below if line numbers move. There is no commit ID
  in these samples. Do not attribute either run to the baseline by date alone.

## What Explorer schedules and what actually calls what

The tray table contains function pointers at 0x18-byte intervals. Selected
slots in ascending address order are below. Intervening entries are omitted.
The table gives scheduling order. Parallel tasks, callbacks and gates prevent
reading this as a timeline of completed work.

| Pointer RVA | Target RVA | Task |
| --- | --- | --- |
| 204000 | 6d320 | DesktopApiSurface |
| 204018 | dfc80 | TaskbarApiSurface |
| 204048 | dfbd0 | ImmersiveShellAndTaskbar |
| 204078 | 36180 | NotifyApiSurfaceReady |
| 204090 | 7cf30 | RestartSavedApps |
| 2040a8 | 82420 | WaitForDesktopVisuals |
| 2040c0 | dfbe0 | SignalDesktopSwitch |
| 2040d8 | 81570 | AfterDesktopSwitch |
| 2040f0 | cc30 | DesktopStartupApps |

There are **two saved-app call sites**. At 7cf44–7cf79 the early task tests
`IsAppRestartEnabled` and clean boot, then calls `RestartSavedApps(true)` or
advances switch readiness. The worker also has a path through 83970–8397b
that calls `RestartSavedApps(false)` when the preference test returns false.
The wrapper at 7cffc branches to different implementations (9f294 and 9d474).
The first arranges additional logon work and detaches. The second path's
eligible payload needs tracing. It would be wrong to infer that disabled
restartable apps should be opened, or to replay both branches. Lotus has no
corresponding restore pass. Treat reopen-after-sign-out separately from Run.

At cc64–cc85 Explorer checks for a wizard-only account and submits
`RunStartupAppsThreadProc` (835f0). The worker checks clean boot at 8360c.
`HasRunStuffBeenDone` at 836c1 references `RunStuffHasBeenRun` (6b2f0).
The other check uses `StartupHasBeenRun` (836e8, string 215100) with
`HasPerLogonActionBeenDone`. At 83844–83861 the Run and folder calls have
different conditional branches. A second path at 8390b–8392a also tests
folder state. These are alternative paths, not evidence of two launches.

### Registration order inside the worker

On the path where both groups are due, `ProcessOldRunAndLoadEquals` precedes
`ProcessRun`, then `_ProcessStartupGroup`. The following order comes from
the calls and data, independent of the earlier tray table.

| Explorer evidence | Lotus at this revision | Consequence |
| --- | --- | --- |
| 8384c, 8390b legacy Run/Load processing | No equivalent in classic collection | Check for an actual legacy dependency before expanding accepted commands. |
| 8ba38–8ba44 passes four rows at 207550 to `_RunStartupGroup` | Only ordinary Run | Both policy paths are absent. |
| 8ba4e calls `ProcessPackagedStartupTasks` | Separate MTA after all classic discovery | Requests can overlap classic launches. |
| 8ba53 calls `_ProcessRun6432` | Reads machine 32-bit Run directly, before user Run | Same source class, different execution context and ordering. |
| 1ccab–1cd08 iterates two folder descriptors at 2002b0 | User then common, only .lnk and .exe | Explorer lists common first (0x18, HKLM), then user (0x07, HKCU). |
| 83991–83998 invokes one row at 202d68, HKCU RunOnce, restriction 40000049, flags 09 | Intentionally omitted | A deferred per-user installer action may remain pending. |

The four rows have stride 0x28. At 1b1b5–1b1f7 Explorer checks the restriction,
sets the startup database context and calls `SHEnumRegApps` before advancing.
Under `Software\Microsoft\Windows\CurrentVersion` the rows are:

| Row RVA | Hive and suffix | Restriction | Database label |
| --- | --- | --- | --- |
| 207550 | HKLM `Policies\Explorer\Run` | 0 | null |
| 207578 | HKLM `Run` | 40000046 | Run |
| 2075a0 | HKCU `Policies\Explorer\Run` | 0 | null |
| 2075c8 | HKCU `Run` | 40000047 | Run |

All four carry flags 0x48. A null label does not establish the complete
approval semantics. Do not feed policy rows through ordinary Run approvals
or assume ordinary Run restrictions govern them. First count eligible rows
by source in a disposable profile and compare policy-on and policy-off controls.

The 32-bit helper checks the machine restriction and values (d7be–d7e0),
formats a path from strings 20cf40 and 20cc20 and creates a process at d855
using SysWOW64's `runonce.exe`. The helper name alone does not make these
one-shot registrations. Check environment expansion and child image identity
with a 32-bit fixture before changing the direct native collector.

Machine RunOnce is a different decision. `s_RunOnceMethod` calls
`ShouldProcessHKLMRunOnce` and `HasRunStuffBeenDone` at b624 and b631,
and has an `AicProcessRunOnce` path at b74b. The predicate includes user type,
restriction and key checks (bec9–bf5d). Do not add machine RunOnce to the
ordinary batch. Establish ownership, elevation, deletion timing, failure,
Safe Mode and recovery behavior separately before considering any RunOnce
implementation. No evidence here establishes that another Windows component
did or did not service those entries on the daily installation.

## Lotus sign-in ownership and readiness

1. [Launcher](../../crates/lotus-app/src/shell/main.rs#L69) and
   [policy check](../../crates/lotus-windows/src/desktop/host.rs#L365) use
   HKCU `Software\Microsoft\Windows\CurrentVersion\Policies\System\Shell`
   naming the canonical supervisor executable. The launcher serializes ownership,
   takes the profile grant and falls back to Explorer on missing permission.
   Rehearsal has no startup session. An ordinary Run value cannot replace this
   path. [Dock startup](../../crates/lotus-app/src/app/startup.rs#L27) rejects
   unsupervised standard/development use or exits when a supervisor exists.
   [Setup](../../installer/lotus.iss#L150) removes only a matching bare legacy
   Lotus path, quoted or unquoted. A value with extra arguments can survive.
   Inventory stale entries before suggesting cleanup. No such entry was observed
   or removed in this review.
2. [Session creation](../../crates/lotus-app/src/shell/session.rs#L46) gives the
   recurring Windows desktop first claim, with local controller fallback.
   Ordinary and trial modes start on wallpaper. The supervisor then starts
   the dock. [Taskbar publication](../../crates/lotus-windows/src/desktop/notification_area/readiness.rs#L30)
   follows real button layout. Publication can retry, the broadcast is once per
   receiver and the named event is scoped to supervised sign-in. None is an
   acknowledgment from an app. There is no reason to add a second broadcast
   or wait on this event from the startup worker.
3. [Initial flush](../../crates/lotus-app/src/app.rs#L318) records cold-boot
   time before [message-loop publication](../../crates/lotus-app/src/app/runtime/message_loop.rs#L200).
   Standalone publication requires a ready, clean dock. The [window property
   and posted hint](../../crates/lotus-windows/src/desktop/host.rs#L446) wake
   the supervisor. [Dock validation](../../crates/lotus-app/src/shell/dock.rs#L97)
   checks the starting child, competition, marker and a WM_NULL response with
   a 150 ms timeout. The [periodic path](../../crates/lotus-app/src/shell/supervisor.rs#L131)
   still works if the hint is lost. Subsequent property confirmation can retry.
4. [First-frame handler](../../crates/lotus-app/src/shell/session.rs#L103)
   consumes its once flag, restores the daily grant, attempts the delegated
   switch, optionally begins the one-sign-in controller trial, then spawns
   startup. A failed grant restore propagates before dispatch. The trial can
   add latency here. [Switch code](../../crates/lotus-windows/src/desktop/host.rs#L388)
   checks exact HKLM Winlogon `ShellPrograms\<supervisor path>` DWORD
   `HandlesShellDesktopSwitchEvent=1`, policy and ownership. It only opens
   the existing event. Ordinary Userinit release remains possible. A skipped
   or failed signal does not gate the app batch. The earlier guest's improved
   transition measured reveal timing, not faster app startup. Keep delegation
   out of general rollout pending failure-before-frame recovery evidence.

## Omissions, duplicates and stalls

* [Classic selection](../../crates/lotus-windows/src/desktop/host/startup/classic.rs#L51)
  collects machine native, machine 32-bit, user native, user folder, common
  folder. It skips Run value name Lotus, rejects ambiguous or missing EXEs,
  and limits folder extensions. It reads user approval first, then machine
  for allowed machine candidates. Absence permits, unknown data vetoes.
  Same-name user and machine registrations can therefore interact. Test
  conflicting approvals before changing precedence. An excluded item could
  be folder metadata. Counts alone cannot identify a missed app.
* Classic deduplication uses normalized path plus exact arguments. A link and
  its target, two link paths, or differently spelled arguments can survive.
  [Activation](../../crates/lotus-windows/src/activation.rs#L316) opens links
  literally to preserve their options. Compare identity, arguments, working
  directory and show state before suppressing any pair. Never merge by basename.
* [Batch](../../crates/lotus-windows/src/desktop/host/startup.rs#L34) does
  synchronous discovery on a background thread before [the volatile claim](../../crates/lotus-windows/src/desktop/host/startup/logon.rs#L50).
  Slow redirected folders or file probes can delay every source, including
  packages. A replacement can retry before claim. After claim, a crash, a
  failed worker spawn inside the batch or a temporary source failure can leave
  work undone for this authentication LUID. A claim error permits another
  supervisor to repeat work. Dock restart alone retains the session guard.
  Do not clear a claimed batch on partial failure or write Explorer's markers.
* [Return to Windows](../../crates/lotus-app/src/shell/main.rs#L119) can
  start Explorer in the same logon. Its two checks have no demonstrated
  knowledge of `Software\Lotus.SignIn\<LUID>`. A competing-desktop check
  stops later submissions but cannot recall accepted ones. Test this boundary
  first with a multi-instance fixture. A single-instance app can hide replays.
* [Packaged startup](../../crates/lotus-windows/src/desktop/host/startup/packaged.rs#L23)
  verifies two class registrations and pins Windows.ApplicationModel.dll.
  The installed System32 file hash matches the source
  (`ACE091B12EE2D36514EA89E2D03E15B449FB987FDAE159902A149C83117C8A9E`).
  This proves neither class registration nor activation. Keep the guard on
  servicing changes. Enabled states 2/4 are staged by folded identity and
  exact task ID, with explicit veto winning. Distinct task IDs survive.
* Alias ownership transfers before activation through a zero-capacity channel.
  Only proven bare family aliases qualify. On the five-second comparison
  timeout classic keeps ownership and the late sender drops matching tasks.
  If transfer succeeds but activation fails, the classic entry stays suppressed.
  Retrying blindly risks duplicates. Record transfer outcome separately from
  activation result. Enumeration polls every 20 ms while active with no overall
  deadline. Synchronous activation serializes later tasks. The five seconds
  bound neither operation. Ordinary classic work can proceed alongside the
  wait, with up to two classic callers. Preserve this isolation.

## Where time went

Explorer reads HKCU `Software\Microsoft\Windows\CurrentVersion\Explorer\Serialize`
values `WaitforIdleState` and `StartupDelayInMSec` (8372c–83788).
The former is initialized to one on the read path. A missing delay can lead
to 10,000 ms when restart is off and the idle flag is zero, or zero otherwise
(83794–837ba). Explicit delay is capped at 3,600,000 ms. Message processing
at 837d7 and conditional idle waiting at 837e5 are separate. There is no
universal ten-second sleep to reproduce. Lotus imposes neither wait.

| Existing log sample | Classic selection to result | Packaged selection to result |
| --- | --- | --- |
| 18 Dec, PID 23444, lines 4451–4461 | 20:28:57.598 → .644, 46 ms | 20:28:57.646 → .693, 47 ms |
| 19 Dec, PID 10256, lines 6032–6045 | 10:53:58.045 → .145, 100 ms | 10:53:58.092 → 10:54:00.717, 2,625 ms |

Both classic selections show four Run, zero folder, five disabled, two excluded,
zero unknown, duplicate or unavailable. Four accepted, none superseded. Each
packaged view had one selected and accepted. The second packaged interval
extends well past classic completion. It includes scheduling and logging and
does not establish app readiness or identify a blocking API.

On 19 Dec dock PID 10328 logged 361 ms total at 10:53:57.427 (6017–6018),
including 208 ms graphics/window, 91 ms integration/placement and 32 ms frame.
The 618 ms until classic selection includes unmeasured handoff and discovery.
Wallpaper logged three decoded frames 3 ms before selection. Its [worker and
poll](../../crates/lotus-windows/src/desktop/host/background/wallpaper.rs#L43)
are asynchronous. Proximity does not prove blocking. The material probe's
dock-ready sample at 10:53:59.038 came after classic completion and cannot
serve as the launch gate timestamp. Two samples establish no trend.

## Decisive follow-up experiments, in order

1. Add monotonic spans for frame publication, hint receipt versus timer,
   successful probe, grant restore, switch result, batch entry, each source's
   discovery, claim disposition, alias transfer, enumeration and each launch
   return. Count exclusions by reason and source. Use per-run opaque IDs and
   no command lines. Compare cold sign-ins separately from replacement docks.
2. In a disposable matched profile compare Explorer and Lotus using distinct
   multi-instance fixtures for ordinary Run, 32-bit Run, both folders and
   packaged startup. Capture request, child start, arguments matched by the
   fixture and ready signal. Repeat dock restart, supervisor replacement
   before/after claim, return to Explorer after dispatch and fresh sign-in.
   Require one launch per intended registration, zero disabled launches and
   a new batch only on the new logon. Record which shell submitted each.
3. Isolate policy Run, same-name approvals, link plus EXE, and a delayed alias
   on either side of the timeout. Verify both ownership and resulting process
   counts. Compare a slow folder with a normal folder. Only if discovery
   dominates, prototype overlapping read-only package discovery while keeping
   activation behind ownership and alias resolution.
4. Separately compare restart preference on/off across sign-out with a
   restartable-only fixture, a Run-only fixture and one eligible for both.
   Then test user RunOnce success/failure and consumption under Explorer
   alone as reference. Keep machine servicing and privilege-sensitive cases
   outside the ordinary launcher. Promote only gaps demonstrated by those
   controls. Do not broaden command parsing or add a blanket startup delay.
