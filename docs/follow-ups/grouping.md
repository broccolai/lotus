# Dock grouping follow-ups

## Preserve profile labels during catalog refresh

Medium priority. Distinct profile buttons can become visually indistinguishable.
Observed in an offline projection with one registered Editor ID, three named
pins and no installed launcher rows. All three displayed “Editor”.
`shell/core/src/dock.rs` in `project_dock` also selects the registered icon
when the launcher is missing. Try the saved label and icon for competing
pins without a matched launcher. Verify that the labels stay distinct during
refresh and exact launcher artwork returns when the rows reappear.

## Distinguish pin creation across explicit IDs

Medium priority. A second application can lose the Pin action's effect.
Observed in source at `features/dock/src/model.rs` in `prepare_pinned`.
The duplicate check rejects an identical launch signature before comparing
app IDs. Whether two such apps can be independently launched is unverified.
First exercise two distinct explicit IDs with a shared command in the dock
model and verify activation in a guest. If independently launchable, allow
both pins and verify that removing either leaves the other intact while
same-ID duplicates remain rejected.
