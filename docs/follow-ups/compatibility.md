# Compatibility follow-ups

## Preserve failure categories in optional feature logs

**P3 · Diagnostic impact.** A missing file can send a maintainer looking
for a new ABI when the immediate problem is unavailable evidence.

**Observed in source.** In `start_route.rs`, the StartKey guard logs
`kernel mismatch` for every failure. In `startup/packaged.rs::start`, the
PackagedStartup guard collapses image and class failures into
`unverified registration or build`. The compatibility assessment distinguishes
these cases. No live sign-in failure was observed.

**Next step.** Give these two callers a short, path-free failure category
from the use-time check. Preserve their existing skip behavior.

**Proof.** With disposable inputs, compare missing and changed kernel
images, then missing and redirected WinRT classes. Each pair should produce
distinct log messages, skip the affected operation and leave the other
feature available.
