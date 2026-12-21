# Settings follow-up

## Reopening Settings with a request still in the inbox (resolved offline)

A rapid reopen could discard an accepted Apply. In `4642246`, Settings waits
for the old inbox to drain and persistence to finish before taking the new
snapshot. A disposable fixture exercised the window methods with simulated
process and pipe state. It verified one request, delayed EOF, the latest
focus request, healthy reuse and separate reply channels. No live UI test.
