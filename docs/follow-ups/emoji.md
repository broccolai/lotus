# Guest preflight exit status

**Low priority, diagnostic reliability.** The shared
[preflight](../../scripts/diagnostics/lotus-lab/preflight.ps1) prints
MISMATCH, unavailable or lookup failed in its final module loop and then
disposes the registry handle without returning a failure status. This is
observed in source. A runner checking only process exit could accept a
mismatched image. No such acceptance was observed in the paired trial.

Check the harness consumers, then add an opt-in strict exit status for
the pinned module and registration checks. Preserve all summary lines.
Verify with transient inputs that one bad hash, one absent registration
and one lookup error each produce a nonzero strict exit while a matching
set returns zero and the existing report-only mode stays unchanged.
