# Snap after sign-in and the remaining Application Manager dependencies

19 December 2026 · Lotus `e0ae3e4` · offline source and existing file evidence only

> **Historical incident.** The permission and shutdown analysis below describes
> `e0ae3e4`. For v2 `dce6da4` use the [dependency matrix](../application-manager-startup.md#removal-checklist)
> and the [current sign-in differences](#what-still-consumes-application-manager).
> The proposals at the end predate v2 and are not a list of outstanding work.

## Incident assessment

The most recent recorded sign-in selected the ordinary Lotus desktop. That is enough to explain the loss of native Snap. The dock can look healthy in this mode. The old Lotus tiler is retired and the acrylic helper supplies no Snap implementation. Investigate the transition **between sessions** before changing the Windows component set.

Evidence from the existing local `%LOCALAPPDATA%\Lotus\logs\lotus.log` (version 1.3.0, times as recorded) and the six permission filenames in `%LOCALAPPDATA%\Lotus\standalone-lab` follows. This is a file snapshot, with no observation of input, running processes, registry or Windows event logs. A log version does not identify an exact source revision.

| Time | Observed | Interpretation |
| --- | --- | --- |
| Dec 18, 20:28:55 | PID 7680 logged “Native view ready” and “Native desktop services ready”. PID 23444 started dock 29700. | Consistent with a supervised Windows desktop child. These success messages can carry error severity through `record_message`. Read their text. |
| 20:28:58 to 20:29:25 | PID 25772 reported matching monitor counts of 3 and capture items 3/3. Supervisor reached dock-ready and settled with no competition reported. | Good startup evidence. No record here of the supervisor collecting exit success, a later clean child stop or a successful grant rename. |
| Dec 19, 10:53:57 to 10:54:27 | PID 10256 logged desktop registration, before-components and dock start 10328. PID 10316 published messages and acrylic. The dock became ready and the session settled. No corresponding native readiness or monitor check in this sequence. | Positive evidence of the material path. The logged policy change from NoData to Enabled describes DWM transparency in [policy.rs](../../windows/native/src/desktop/host/policy.rs), unrelated to Winlogon shell selection. |
| File snapshot after that startup | Only `daily-sign-in` among the six markers, pointing to the installed per-user Programs\LotusShell launcher. | Consistent with ordinary recurring Lotus. A marker's modification time is a poor renewal timestamp because restoration renames the file. Lock file presence says nothing about current lock ownership. |

**Leading hypothesis** — the preceding session failed to renew native mode, possibly during sign-out. A stale running marker would already have been retired during the next claim. An explicit cancellation or re-arm of ordinary mode can produce exactly the same result. There is no matching native verification error in the observed startup sequence. A simple path mismatch alone normally leaves a mismatched native-daily file behind. Nothing here identifies who removed a grant, proves a crash or establishes a Windows update, policy change or IAM failure. The earlier 17:01 session also reported native readiness and 3/3, so avoid mixing its check with the 20:28 session.

## Follow the two permissions separately

Source paths below use [shell](../../shell/app/src/supervisor/) for the launcher and [host](../../windows/native/src/desktop/host/) for Windows ownership.

1. **Selection.** [main.rs](../../shell/app/src/supervisor/main.rs) accepts the no-argument sign-in when [selected_by_policy](../../windows/native/src/desktop/host.rs) can canonicalize both the executable and the trimmed, optionally quoted HKCU `Software\Microsoft\Windows\CurrentVersion\Policies\System\Shell` path to the same file path. Arguments appended to the value fail that comparison. A mismatch rejects the entry before claiming. An existing recovered shell discards just the one-use requests. Supervisor, shell and profile leases guard against competing consumers. Rehearsal skips claims.
2. **Claim.** [permission.rs](../../shell/app/src/supervisor/permission.rs) compares marker contents as paths without policy canonicalization. Unreadable or malformed content can look absent. Under the short permission lock a matching `daily-sign-in` wins over `next-sign-in` and moves to `starting`. Otherwise only a matching next-sign-in under one hour old can run once, without native services. No eligible ordinary grant leads to Windows recovery. Old pending files confer no permission.
3. **Native choice.** On daily claim, read `native-once`, remove it and stale `native-running`, then prefer a matching trial, deleting a conflicting matching recurring grant. Trial starts the limited controller after first frame and never renews. With no matching `native-daily`, select Off. Otherwise rename it to `native-running`, release the short lock and verify the approved Windows classes and service provider. An error here logs under `shell.native_daily` and selects Off. A failure after claim drops the pending grant. A failed rename can leave the armed file intact.
4. **Start.** [Session::begin](../../shell/app/src/supervisor/session.rs) requests the Windows desktop only for recurring native. The Shell32 child gets first claim and up to 45 seconds. If unavailable, the supervisor tries a local controller with a 40-second startup wait. Both embedded paths require additional host initialization, including matching symbols and Win+Z reservation. Child failure alone need not lose Snap. Failure of both before first frame can consume ordinary permission too. Off starts wallpaper and may add material services. The first responsive dock restores only `daily-sign-in`, once, independently of native health.
5. **Verify.** [ServiceCheck](../../shell/app/src/supervisor/session/service_check.rs) starts one external client on an eligible tick after first frame and readiness. [check_native_services](../../windows/native/src/desktop/host/native_trial.rs) verifies the build, external provider, positive monitor count equal to Win32 and a positive-sized capture item for every monitor. It checks no view identity, drag, placement, candidate list or input. A display race or capture failure can cost next session's Snap while this session still works. At 30 seconds timeout wins even before reading status. Finish only polls once, never starts a missing check and can drop a still-running client.
6. **Renew.** [event_loop.rs](../../shell/app/src/supervisor/event_loop.rs) reaches Session::finish on normal return as well as sign-out. Only a passed check, accepted shutdown and still-held renewal permit restoration. The original pending file must exist, match the executable, have no armed successor and still have matching ordinary daily permission. Missing pending is treated as cancellation or supersession. Errors and unwinding drop pending files. Abrupt termination can leave stale files which the next claim removes. A clean Quit can renew, while a user-requested sign-out can fail to renew.

### How renewal can disappear without a useful explanation

| Trigger | Source behavior and consequence |
| --- | --- |
| Repeating ordinary setup | `arm` removes **all six** before publishing daily or once, even for the same path. Failure to publish after removal can lose the prior selection. Native setup removes the three native markers before publishing. Cancel and cancel-native deliberately invalidate pending grants. Neither command necessarily changes the active controller. |
| Dock recovery | [Dock::poll](../../shell/app/src/supervisor/dock.rs) distinguishes an orderly restart from failure or a forced/unsuccessful stop. A single failed poll outcome or unclean stop disqualifies renewal. A successful replacement resets neither that decision nor the grant. A clean settings restart alone is insufficient to explain the incident. |
| Competing shell | Another shell owner or foreign, duplicate or secondary tray can trigger quit and disqualification. The supervisor checks again immediately before finish. `disqualify_native` drops the grant without recording why. A settled sample covers only that instant. |
| Desktop child loss | [maintain](../../windows/native/src/desktop/host/view_process.rs) allows one replacement, then [background.rs](../../windows/native/src/desktop/host/background.rs) can return to wallpaper. Session still holds DesktopChild and its original check state. A replacement can look functional but cannot pass stop. A missing child returns false. Local unexpected exit instead switches to material and drops renewal. |
| Sign-out ordering | Background handles confirmed WM_ENDSESSION by requesting pump exit. The supervisor also checks SM_SHUTTINGDOWN after fetching an action. Desktop maintenance can run first on a timer. The desktop child may already have exited when stop begins. Even an already-exited successful child fails this gate. A live original child needs a successful observed exit within the four-second stop path. The browser itself must stop its controller. [controller.rs](../../windows/native/src/desktop/host/controller.rs) rejects an already-finished thread, requires a posted stop and true join, and bounds the thread wait at two seconds. No guarantee the parent wins that ordering. |
| Early return or partial finish | A propagated error can bypass finish entirely. Waiting, incomplete check, failed stop and absent renewal can each skip restore with no final reason. A successful pending-file deletion is silent. The old observation is then unrecoverable from the next marker listing. |

The sign-out ordering is a concrete race to instrument, **not a proven event on this PC**. In particular, a child disappearing before the parent's request and a child reporting failure after the request currently collapse to false. The general sign-out wording in [standalone-shell.md](../standalone-shell.md) should be qualified by its stricter recurring-native section.

## What still consumes Application Manager

The [v2 ledger](../application-manager-startup.md#explorer-and-the-26h2-evidence)
tracks the Windows subscription chain, the separate Lotus startup requirement,
and [per-feature removal checks](../application-manager-startup.md#removal-checklist).
The December 19 incident identifies a mode change. It cannot establish that
IAM itself failed.

Three differences matter when reading a v2 log at `dce6da4`.

* [Permission selection](../../shell/app/src/supervisor/permission.rs#L182)
  can choose DesktopOnly for ordinary daily use or deferred compatibility.
  [Session::begin](../../shell/app/src/supervisor/session.rs#L61) can therefore
  produce a Shell32 browser with no controller. Check the recorded mode.
* On a [responsive dock poll](../../shell/app/src/supervisor/event_loop.rs#L138),
  [confirm_native](../../shell/app/src/supervisor/session.rs#L262) can restore
  a pending grant after the external check passes and, for a desktop child,
  the original desktop is ready. Only a still-pending grant goes through
  the check-and-stop decision in `finish`. A restored grant proves no Snap UI.
* [desktop_changed](../../shell/app/src/supervisor/session.rs#L196) discards
  the old check and declines pending renewal on replacement. Recovery starts
  a fresh check without a renewal grant. Neither the old sign-out hypothesis
  nor a new monitor count explains a missing view on its own.

## Reduce customizations by changing ownership

**Preferred supported direction on Pro, if Explorer is acceptable.** Keep Explorer as the sign-in shell and make Lotus an optional companion. The [local platform assessment](../application-manager-startup.md) identifies no documented replacement-shell API for starting IAM. Windows custom shell policy selects a program. It supplies neither the required process identity nor a Snap service contract. The documented app participation model for [Snap layouts](https://learn.microsoft.com/en-us/windows/apps/desktop/modernize/ui/apply-snap-layout-menu) concerns eligible app windows and their maximize controls.

* Give Windows exclusive ownership of desktop registration, tray reception, session startup, native view events, hosted presentation and system shortcut handling. Retire the embedded controller, compatibility change, symbol dependency, event relay, presenter and Win+Z reservation together on that path. Avoid starting Explorer alongside a running standalone supervisor. Existing competition detection deliberately ends that arrangement.
* Keep Lotus search, dock rendering and optional switcher using its [window tracker](../../windows/native/src/applications/window_tracker/events.rs). Use ordinary top-level window observation and activation for Lotus UI. For a reserved dock evaluate the documented appbar contract with Explorer, including position changes and removal. Do not claim Explorer's tray classes or globally overwrite its work area. Tray callbacks, taskbar replacement and exclusive desktop appearance are product trade-offs. A companion path needs its own routing because standalone ownership checks will reject Explorer.
* Delegate packaged launches to normal Windows activation and let Windows present the target. Keep the Lotus switcher opt-in with a single shortcut owner. Rely on Windows startup handling for existing registrations. Validate no duplicate starts and that Lotus itself launches once. Keep automatic recovery and explicit user choice separate from any future migration.

**If Explorer-free operation is mandatory**, retain a clearly labeled reduced mode with wallpaper, dock, tracking, classic controls and independently verified services. A documented window-positioning feature could place ordinary eligible windows on explicit request. It would need its own work-area, DPI and minimum-size handling and would provide no native Assist, group integration or hosted-app guarantee. The public desktop folder view comparisons also showed extra namespace items. V2 now has a browser-only path, which still uses private shell integration.

**Eligible managed editions only.** The repository's [Shell Launcher v2 assessment](../application-manager-startup.md) records Enterprise, Education and IoT Enterprise eligibility and excludes this Pro case. A Microsoft-owned custom shell host is a candidate for evaluation with Lotus as the managed application. Its static initialization path does not establish Snap, Assist or Settings behavior. Do not infer support from file presence. No supported drop-in IAM substitute was identified in the local evidence. No additional Windows modifications are proposed.

## Make every downgrade explainable

1. **Record intent separately from authorization.** Persist the user's requested mode and a last-outcome record for display only. Keep the current one-use and pending safeguards. Never promote an orphaned running marker or synthesize consent from policy, logs, an old build or a successful dock. Preserve explicit cancellation, replacement and Explorer recovery.
2. **Record before consuming.** Under the existing short lock capture attempt ID, mode, marker state (absent, mismatch, unreadable, stale, claimed), launcher identity and previous unfinished stage. Record successful claims, ordinary restoration, explicit setup/cancel, check exit, child generation, dock failure, competing owner, stop request/result and final renewal disposition. Record reasons before dropping the grant, including early errors. Keep a small durable outcome across log rotation. Avoid titles and user paths. Do not hold the lock while waiting for COM or processes.
3. **Give the user a visible outcome.** Surface current mode and next sign-in separately. For example, “Native Snap is off. The previous desktop closed before Lotus could confirm shutdown.” Use “Previous session ended without a recorded result” when that is all the evidence supports. Show an explicit verified re-enable action only in an eligible session and explain when it takes effect. Warn before ordinary setup clears native consent. Leave deliberate cancellation quiet but inspectable.
4. **Tighten the decision evidence first.** Return typed outcomes instead of a boolean stop. Distinguish already exited, replacement, missing owner, request failure, timeout, nonzero exit and controller failure. Record whether shutdown was requested by Windows or Lotus and whether the original child acknowledged it. Preserve failure on uncertainty. Do not simply accept every zero exit. A replacement must never inherit a previous generation's check as proof of its own health. Separate capture capability from view health in reporting before reconsidering renewal criteria.
5. **Review the next authorized evidence in order.** Compare the exact path and prior outcome before any re-arm, then the two claims, first frame, check collection, original child lifetime and final grant result. The existing [snapshot script](../../scripts/diagnostics/read-shell-startup.ps1) checks the policy basename and marker presence only for those fields. It cannot validate grant contents or reconstruct deleted files. No script was run here.

Future acceptance cases should cover two consecutive normal sign-outs, quick sign-out before the check, desktop-first exit, clean dock restart, forced dock replacement, child replacement, display-count change, build mismatch, cancellation during startup, repeated ordinary setup and interrupted startup. For each, require a named current mode, next mode, reason, expected grant state and visible result after the next sign-in. Require no silent loss and no automatic re-grant after cancellation or an unverified shutdown. This report makes no runtime, build or system changes.
