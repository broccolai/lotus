# Banner investigation follow-ups

## Retry failed message registration on a later acquisition

**P2, recovery after a transient failure.** Observed in source at `6c297ac`.
[Lease::acquire](../../windows/native/src/desktop/notification_area/minimize.rs)
and [Supervisor::forward_view_event](../../windows/native/src/desktop/host.rs)
both store the result of RegisterWindowMessageW in a process-wide OnceLock,
including zero. A first failure therefore disables that route even if the
receiver is recreated in the same process. No guest sample establishes
that registration failed during the banner run.

Cache only successful IDs. Allow a bounded retry at the next acquisition
or controller attachment, away from the hot message path. Verify with a
transient stub returning zero then a valid ID. The failed attempt must
neither claim taskman nor post message zero. A later acquisition must
recover without displacing another owner, and subsequent events must reuse
the successful ID.

## Apps asking whether to show notifications receive an undefined answer

**P2, observed on 26300.10251.** With notifications on, Do not disturb off
and Focus inactive, SHQueryUserNotificationState returned S_OK with 0 under
pre.13 and 5 under Explorer. The [tray window](../../windows/native/src/desktop/notification_area.rs)
passes message 0x4ef to DefWindowProcW. Shell32 copies the reply directly.
An app relying on this advisory query may suppress its own alerts. The Lotus
calibration stopped before Show, so this does not establish a delivery failure.

For a future comparison, keep the Explorer requirement of 5. Only for a
verified Lotus session with independent idle, ownership, DND and Focus checks,
record S_OK with 0 as unsupported and let the synthetic send measure delivery.
Reject other non-5 results. Verify the status and visible banner separately.
Before implementing the tray reply, compare idle, busy and presentation states
with Explorer. Never hardcode 5.
