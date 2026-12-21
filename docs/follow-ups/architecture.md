# Settings follow-up

## Reopening Settings with a request still in the inbox

**Medium priority.** A rapid reopen could lose an Apply before it reaches the
save worker. This is a code-path finding. User-visible loss is unconfirmed.

In `shell/app/src/settings/window.rs`, the reader can set `Inbox.pending`
and then mark the pipe disconnected. `SettingsWindow::disconnected` waits for
the request to drain, but `SettingsWindow::open` checks the raw disconnect
flag and closes the old session immediately. A Search or dock action can
reopen Settings before the next Settings turn in `message_loop/events.rs`.

Use a disposable pipe fixture to queue Apply, close the writer and request
reopen before dispatch. If reproduced, defer replacement until dispatch.
Verify one save of the old edit, no reply sent to the new session and an
intact new draft when that save completes.
