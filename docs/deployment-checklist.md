# Lotus sign-in and deployment checklist

Use a fresh copy of this table for each handoff. Record the source revision, build hashes, Windows build, observation time and which processes actually restarted. Keep a row for anything intentionally off or still under investigation. A successful command, a matching file and a working feature answer different questions.

## Features to carry forward

Review this list against the previous release. For each affected row, record
what was checked on the candidate and what remains unverified. Carry unresolved
items into the next handoff. Add a row when a new feature becomes part of the
daily desktop. Name any deliberate removal in the release notes.

| Area | Keep working |
| --- | --- |
| Sign-in and recovery | Full native services after a second sign-in, one desktop, startup apps once, Explorer recovery. Check Welcome separately, including after a versioned update. |
| Windows features | Edge Snap and Assist including portrait halves. Win+Shift+S through pasting the image after the selector exits. |
| Desktop | Wallpaper at reveal, icons, selection rectangle, context menu dismissal. |
| Dock | Only visible docks reserve space. Check maximize, fullscreen, auto-hide, acrylic, horizontal reorder and popup alignment. |
| Apps and input | Win opens Lotus search, shortcuts still work, launch once, restore, minimize and switch windows. |
| Status | Tray menus and dismissal, badges and progress, media controls, hardware volume and mute keys. |
| Setup and updates | First run only on new profiles, retained settings, persistent About action, correct restart timing and full service renewal after an upgrade. |

The workspace gate exercises launcher selection, full sign-in requirements and
the About action. A passing gate alone cannot verify the visible behaviors above.
Verify Welcome on new selections and after repair on existing installations. Win+Z, banners and the emoji picker are outside
this baseline. See the historical evidence below for known gaps.

## Before saying a build is staged

1. Run the [workspace gate](../scripts/ci/verify.ps1), then build the release supervisor, dock and Settings together. Record any local changes outside the source checkpoint. Keep the previous working set available.
2. Run [read-shell-startup.ps1](../scripts/diagnostics/read-shell-startup.ps1) before and after installation. By default it compares the policy installation against target/release. Supply -BuildDirectory for a frozen build. Require three SHA-256 matches for a full deployment. A missing, redirected or unreadable path is unknown. Do not use an in-progress build.
3. Check the requested mode and current owner separately. For recurring native use expect daily-sign-in and native-daily for the exact policy path, no pending attempt, and a healthy outcome after stabilization. Check [the ownership report](../scripts/diagnostics/observe-desktop-shell.ps1) for duplicate shells. A prior outcome can survive a session change.
4. Check each feature's independent prerequisites below. Explicitly list anything omitted. Only refresh with permission. [update-dock.ps1](../scripts/diagnostics/update-dock.ps1) previews by default and replaces the dock and Settings together with -Apply. The supervisor is a separate next-sign-in deployment.
5. After sign-in, repeat the report after the first 30 seconds. Match supervisor, desktop and dock PIDs and times to the current log. Check for replacements and exits. Winlogon 1002 may name userinit.exe. Correlate it with the session before attribution. Run [read-startup-timings.ps1](../scripts/diagnostics/read-startup-timings.ps1) with -Path pointing at the local Lotus log. Keep personal paths, commands and window names out of shared reports.
6. Verify the actual interactions on the intended PC. Mark each as passed, failed, skipped or unknown and identify the tested build. Carry earlier evidence forward only with its date or build. Use the [component catalogue](windows-shell-components.md) for component-level research.

For the [Welcome handoff](welcome-handoff.md), check the registration against
the actual sign-in path. A disposable guest recovered to Explorer in about six
seconds with missing grants. This covered deliberate fallback only. Verify
the signal and the visible transition separately after any approved change.

## Work-area startup update, 19 December 2026, 15:50 GMT

The supervised diagnostic refresh reached SPI_SETWORKAREA but never logged a
return before replacement at 30 seconds. Its replacement reused the reservation.
The revised dock observed the target rectangle on the same display in 16 ms,
drew its first frame at 286 ms from startup and completed the Windows call
after 877 ms from call entry. No retry. This confirms early progress during a
real broadcast. The original 30-second delay did not recur in the fixed run.
The previous input health warning also appeared after display refresh.

All three installed hashes matched. Recurring native and Welcome delegation
remain selected. The dock is live. The supervisor and first Welcome reveal
still need a physical sign-in check.

~~~text
lotus-shell.exe     9706E5D9674462B6DE5C095B51516A5236C5B5411FE4EEC66FCE8A2060F426CF
lotus.exe           635AC4E909B944B6139643024B878B95C4B1BD8CB53AE12D11D0BCBA6A69538E
lotus-settings.exe  0FAD45E1FDC099ACC0261849C380EEB60EDC399052413CFBA65E68A75CEE145C
~~~

## Welcome handoff update, 19 December 2026

After the audit below, the owner opted in. The installed launcher matched
the recorded SHA-256 and all three files matched the build. Verified DWORD 1
for the selected launcher, recurring native requested, and the separate
initialization wait absent. First physical sign-in and visual check pending.

## Physical PC audit, 19 December 2026, 14:02 GMT

Installed all three release files from the badge change based on 0bebae2. All three hashes matched. The supervisor and its Shell32 desktop remained on the 13:53 build. The refreshed dock reported a first frame in 770 ms and answered the supervisor's health check. Settings was closed. No VM run or sign-out for this change.

| Capability | Implementation and selection | Evidence and next check |
| --- | --- | --- |
| Recurring native shell | Installed, recurring native requested, no one-use markers | DesktopChild owned the desktop, no Explorer, healthy outcome. Repeat on the new supervisor after login. |
| Desktop recovery | One supervised replacement, then wallpaper recovery. Touch keyboard component 94 excluded again | The 13:45 session lost both desktop children despite persistent markers. Cause unconfirmed. Stable owner at 13:53 and after refresh. See [recovery evidence](standalone-shell.md). |
| Shell32 wallpaper, desktop icons, marquee and menu | Native desktop enabled | View ready at 13:53:25, desktop 483 ms, responsive dock 1555 ms. Check drag selection and click-away on real desktop. |
| Welcome reveal | Signal implemented, **machine delegation absent**. Separate initialization wait absent | Guest evidence only. Userinit still controls reveal here. Require recovery testing and explicit admin approval before enabling the [machine registration](explorer-parity.md). Verify shell.desktop_switch success and visually check reveal. handoff_ms alone cannot establish either. |
| Native edge Snap and Assist | Application Manager dependency tracked in [native Snap](native-snap.md). Win+Z deliberately excluded | Earlier PC success. Recheck side drag, portrait halves and Assist after sign-in. No picker claim. |
| Screen clipping and copy | Microsoft selector and clipboard broker in native session | Prior PC paste worked. Capture items 3/3 at 13:53. Check Win+Shift+S through paste after selector exits. |
| Startup applications | Classic Run, startup folders, packaged tasks and eligible one-time entries. Gated by logon and policy | Check accepted, omitted and failed counts and actual background launch. Refresh must not replay startup. |
| Launcher and windows | Search, activation, focus tracking, minimize and restore | Check one app launch, focus and restore. Dispatch alone cannot establish visible results. |
| Dock composition and placement | Acrylic enabled, 24% opacity, 8 DIP radius. Fullscreen hiding on, auto-hide and all monitors off | Prior PC appearance confirmed. Earlier guest verified reveal, launcher menu, Escape and re-hide. Check maximized vs fullscreen, monitor changes and popup inset separately. |
| Media and status | Media controls on, metadata off. Volume, network, background apps and date/time on | Check media, volume and status controls. Progress is independent of icon badges. |
| Tray and notifications | Lotus tray and native app callbacks. Toast delivery deferred | Earlier app callbacks worked. Check right-click and dismissal separately from notification banners. |
| App icon badges | Dock and Settings installed, default on, Windows allows badges | Offline grouping and restoration passed. Check Taskbar > Layout > App icon badges with a visible overlay, apply, reopen and restore. Base icons, running marks, progress, attention and tray icons remain independent. |

### Installed SHA-256

~~~text
lotus-shell.exe     48BDF5D43A2D46B005EC2FABC1AA9D1BA701C0B88974599AC5B0F788AC882E1B
lotus.exe           D3780AA6DBEDD4BB9A94B369D1DFB6483CAE0416522A7AB44922632CD0392E88
lotus-settings.exe  0FAD45E1FDC099ACC0261849C380EEB60EDC399052413CFBA65E68A75CEE145C
~~~
