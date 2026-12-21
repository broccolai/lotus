# Runtime scheduling follow-ups

## Continuation repost after a priority message

**Low priority.** An extra posted message can repeat tracker, persistence and
presentation checks after a burst has drained.

**Observed in code.** In `shell/app/src/message_loop.rs`,
`prioritize_continuation_boundary` posts a replacement before processing a
priority message. A mouse message can drain the remaining events itself in
`process_message`. The replacement stays queued even when no work remains.
Its frequency and the effect of removing that extra input-priority opportunity
are unmeasured.

**Next step.** Replay a continuation with one remaining event and a priority
mouse message, then repeat with queued input, a heartbeat, a tracker restart
and a full drain budget. Count posts and input dispatch order. Try relying on
the end-of-pass check only when the pass drained all sources. A fix should
remove the empty pass, keep pending work scheduled exactly once and preserve
hardware input and timer priority under a posted-message backlog.
