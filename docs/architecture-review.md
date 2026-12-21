# Architecture review

Every few releases, pick the last reviewed tag or commit as the baseline.
Use the [architecture plan](architecture-plan.md) to identify who owns each
changed decision. Run these from the repository root in PowerShell, replacing
the example packages with the affected crates and their callers.

```powershell
git status --short
$baseline = Read-Host "Last reviewed tag or commit"
git diff --stat $baseline HEAD -- shell features presentation windows
.\scripts\ci\check-architecture.ps1
cargo tree --locked -p lotus-dock -p lotus-core --depth 1
cargo tree --locked -p lotus-dock --duplicates
cargo clippy --locked -j2 -p lotus-core -p lotus-dock --all-targets --all-features -- -D warnings
```

- Check each new direct dependency against the crate's responsibility. Trace
  duplicate versions with `cargo tree --locked -i name@version` before proposing
  a change. Keep platform calls in adapters and policy in portable crates.
- Inspect functions approaching the 120-line Clippy threshold, new lint
  exceptions and repeated branches. Follow one real caller through failure
  and cleanup. Prioritize duplicate decisions, parallel state that can drift,
  and repeated work per event. Leave similar code alone when its rules differ.
- Pick a small change with a specific invariant. Capture ordering, fallback
  and failure cases before editing. Run the same tests after editing. Prefer
  a private function or enum when it makes the owner or invariant clearer.
- Review the complete diff including new files. Record the baseline, result,
  deferred findings and any Windows behavior still unverified. Run the full
  workspace gate once at integration.

```powershell
cargo test --locked -j2 -p lotus-core -p lotus-dock --all-features
cargo fmt --all -- --check
git diff --check
git diff HEAD
.\scripts\ci\verify.ps1
```
