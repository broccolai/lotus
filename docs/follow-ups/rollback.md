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

## Explain recovery on older fixed launchers

Medium priority. Observed in `docs/standalone-shell.md` under installed 2.0
updates. It states that failed updates never roll back. Once this change ships,
describe the first healthy payload requirement, separate sign-in consent and
the limit when a legacy launcher cannot start the selected supervisor. Verify
the published instructions against the guest sequence in
`scripts/diagnostics/lotus-lab/rollback-failure.md`.
