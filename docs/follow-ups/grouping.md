# Dock grouping follow-ups

## Preserve profile labels during catalog refresh (resolved offline)

`9c2493f` keeps saved profile names and artwork when several pins share
one app and a shortcut is missing. A disposable projection verified three
profiles, fallback artwork, single-pin defaults and restored shortcut art.

Medium priority. Distinct profile buttons can become visually indistinguishable.
Observed in an offline projection with one registered Editor ID, three named
pins and no installed launcher rows. All three displayed “Editor”.
`shell/core/src/dock.rs` in `project_dock` also selects the registered icon
when the launcher is missing. Try the saved label and icon for competing
pins without a matched launcher. Verify that the labels stay distinct during
refresh and exact launcher artwork returns when the rows reappear.

## Distinguish pin creation across explicit IDs (menu fixed)

`9c2493f` uses the same duplicate check for menu eligibility and saving.
The dock launches by target and arguments alone. A disposable fixture
verified that different IDs with identical commands cannot create a second
pin, while distinct profile arguments remain eligible. Independent routing
by ID would require a different launch contract.

The existing saved pins and their launch commands stay unchanged.
