# Rollback follow-ups

## Avoid offering a retained failed build again

Medium priority. Observed in `shell/app/src/settings/updates.rs` and
`installer/lotus.iss::PrepareToInstall`. Update checks use the selected version,
and Setup refuses an existing payload directory. Rollback deliberately retains
the failed directory. A repeated offer while the failed build is still latest
is a hypothesis. Reproduce against a fixed update feed after rollback. If
confirmed, suppress that exact failed build in the offer path while keeping a
newer release available. Verify the retained files remain intact and the newer
build stages normally.
