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

## Explain recovery on older fixed launchers (resolved)

`1a4d6a7` documents the healthy baseline, fresh consent and supervisor
requirements in [the sign-in guide](../standalone-shell.md). The 26300.10251
guest with a pre.13 launcher returned to Explorer after three failed dock
starts, stayed there without consent and recovered the healthy payload once
after renewed consent. The following sign-in selected that payload directly.
