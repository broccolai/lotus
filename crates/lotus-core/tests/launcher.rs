use lotus_core::application::{
    ApplicationIdentity, ApplicationKey, ApplicationMatchStrength, LaunchSpec,
};
use lotus_core::launcher_model::{CursorMove, LauncherModel, QueryEdit, SelectionMove};
use lotus_core::search::{ApplicationEntry, SearchCatalog};

fn catalog(names: &[&str]) -> SearchCatalog {
    SearchCatalog::new(
        names
            .iter()
            .map(|name| ApplicationEntry::new(*name, format!("{name}.exe"), None)),
    )
}

#[test]
fn catalog_refresh_keeps_the_selected_application() {
    let mut model = LauncherModel::new(2);
    model.reset(catalog(&["First", "Chosen", "Third"]));
    model.move_selection(SelectionMove::Next);
    assert_eq!(
        model.selected_entry().expect("selection should exist").name,
        "Chosen"
    );
    model.replace_catalog(catalog(&["New", "Third", "Chosen", "First"]));
    assert_eq!(
        model
            .selected_entry()
            .expect("selection should survive refresh")
            .name,
        "Chosen"
    );
    assert!(model.selected_index().is_some());
}

#[test]
fn result_limit_changes_keep_the_selected_application_visible() {
    let mut model = LauncherModel::new(2);
    model.reset(catalog(&["First", "Second", "Chosen"]));
    model.move_selection(SelectionMove::Next);
    model.move_selection(SelectionMove::Next);
    assert!(model.set_result_limit(1));
    assert_eq!(
        model
            .selected_entry()
            .expect("selection should survive resizing")
            .name,
        "Chosen"
    );
    assert_eq!(model.selected_index(), Some(0));
}

#[test]
fn zero_result_limit_cannot_select_an_invisible_application() {
    let mut model = LauncherModel::new(0);
    model.reset(catalog(&["First", "Second"]));
    model.move_selection(SelectionMove::Next);
    assert!(model.selected_entry().is_none());
    assert!(!model.select_index(0));
}

#[test]
fn selecting_a_row_outside_the_visible_page_is_ignored() {
    let mut model = LauncherModel::new(1);
    model.reset(catalog(&["First", "Second"]));
    assert!(!model.select_index(1));
    assert_eq!(
        model
            .selected_entry()
            .expect("selection should remain")
            .name,
        "First"
    );
}

#[test]
fn query_edits_respect_utf8_boundaries_and_selection() {
    let mut model = LauncherModel::new(5);
    model.insert_text("aé界🪷");
    model.edit_query(QueryEdit::MoveCursor(CursorMove::Previous));
    model.backspace();
    assert_eq!(model.query(), "aé🪷");
    assert_eq!(model.query_cursor(), 2);
    model.edit_query(QueryEdit::SelectAll);
    model.insert_text("Lotus");
    assert_eq!(model.query(), "Lotus");
    assert!(model.query_selection().is_none());
}

#[test]
fn uri_launches_with_case_sensitive_payloads_remain_distinct() {
    let entries = [
        ApplicationEntry::new("First", "https://example.test/First", None),
        ApplicationEntry::new("Second", "https://example.test/first", None),
    ];
    assert_eq!(SearchCatalog::new(entries).len(), 2);
    let uri = LaunchSpec::new("https://example.test/app.exe", None)
        .expect("URI should be launchable");
    assert!(matches!(
        ApplicationKey::from_launch_fallback(&uri),
        ApplicationKey::LaunchSignature(_)
    ));
}

#[test]
fn executable_launches_deduplicate_path_spelling_but_keep_arguments_distinct() {
    let entries = [
        ApplicationEntry::new("First", "C:/Apps/App.exe", None),
        ApplicationEntry::new("Duplicate", "c:\\apps\\app.EXE", None),
        ApplicationEntry::new("Profile", "C:/Apps/App.exe", None)
            .with_arguments(Some("--profile Other")),
    ];
    assert_eq!(SearchCatalog::new(entries).len(), 2);
}

#[test]
fn registered_identity_normalizes_whitespace_and_case() {
    let left = ApplicationIdentity::new(Some(" com.Example.App "), None, None, []);
    let right = ApplicationIdentity::new(Some("com.example.app"), None, None, []);
    assert_eq!(
        left.match_strength(&right),
        ApplicationMatchStrength::RegisteredId
    );
}

#[test]
fn different_registered_applications_cannot_merge_through_shared_aliases() {
    let left = ApplicationIdentity::new(
        Some("com.example.first"),
        Some("same"),
        None,
        ["app.exe"],
    );
    let right = ApplicationIdentity::new(
        Some("com.example.second"),
        Some("same"),
        None,
        ["app.exe"],
    );
    assert_eq!(left.match_strength(&right), ApplicationMatchStrength::None);
}
