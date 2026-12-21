# Rollback follow-ups

## Retire the rollback record with the installation

Medium priority. Observed in `installer/lotus.iss` under `[InstallDelete]` and
`[UninstallDelete]`. Setup removes `lotus-release.json` on root replacement
and uninstall but leaves the new `lotus-rollback.json` behind. The launcher
checks the selected generation and file digests before acting, but a leftover
file can keep the install directory around. Have Setup retire the sidecar
alongside the receipt on those paths. Verify a clean uninstall and a root
reinstall, and confirm payload-only Setup preserves both files until publication.

## Avoid offering a retained failed build again

Medium priority. Observed in `shell/app/src/settings/updates.rs` and
`installer/lotus.iss::PrepareToInstall`. Update checks use the selected version,
and Setup refuses an existing payload directory. Rollback deliberately retains
the failed directory. A repeated offer while the failed build is still latest
is a hypothesis. Reproduce against a fixed update feed after rollback. If
confirmed, suppress that exact failed build in the offer path while keeping a
newer release available. Verify the retained files remain intact and the newer
build stages normally.
