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
