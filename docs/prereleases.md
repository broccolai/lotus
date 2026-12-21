# Lotus v2 prereleases

Use a clean Windows checkout with full Git history, PowerShell 7.3+, Inno Setup 6,
the Rust toolchain and GitHub CLI authenticated for this repository.

1. Bump the workspace and lockfile version to 2.x.y-pre.N and commit all release changes.
2. Run `./scripts/ci/Publish-Prerelease.ps1` for an optional local rehearsal.
3. Create an annotated tag at HEAD with user-facing release notes and push the branch
   and tag together. For example, set `$tag` to the new version with its v prefix
   and run `git push --atomic origin HEAD:refs/heads/v2 "refs/tags/$tag"`.
4. Run `./scripts/ci/Publish-Prerelease.ps1 -Publish` from that same clean commit.
   It checks the remote tag, verifies the framework and workspace, builds locally,
   and checks the uploaded files before publishing. Packages stay under `dist`.

GitHub Actions skips v2 prerelease tags. Stable releases still use the hosted workflow.
If the upload stops, inspect the draft and its assets before recovering it. Never move
a published tag or replace published files.
