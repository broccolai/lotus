use lotus_core::launcher_model::{CursorMove, QueryEdit, SelectionMove};
use lotus_core::search::{SearchCatalog, SearchUsage};
use lotus_search::command::CommandId;
use lotus_search::controller::{SearchController, SearchMode};

fn command_controller(limit: usize) -> SearchController {
    let mut controller = SearchController::new(limit, SearchUsage::default());
    controller.begin(None, SearchCatalog::default());
    assert!(controller.insert_text(">"));
    controller
}

#[test]
fn cursor_edits_preserve_the_selected_command() {
    let mut controller = command_controller(3);
    controller.move_selection(SelectionMove::Next);
    let selected = controller.selected_command();
    assert_eq!(selected, Some(CommandId::OpenVolumeMixer));
    assert!(controller.edit_query(QueryEdit::MoveCursor(CursorMove::Home)));
    assert_eq!(controller.selected_command(), selected);
    assert!(controller.edit_query(QueryEdit::SelectAll));
    assert_eq!(controller.selected_command(), selected);
}

#[test]
fn invisible_command_rows_cannot_be_selected() {
    let mut controller = command_controller(2);
    assert!(!controller.select_index(2));
    assert_eq!(controller.selected_command(), Some(CommandId::OpenSettings));
}

#[test]
fn zero_visible_results_disable_command_actions() {
    let mut controller = command_controller(0);
    controller.move_selection(SelectionMove::Next);
    assert_eq!(controller.commands(), []);
    assert_eq!(controller.selected_index(), None);
    assert_eq!(controller.selected_command(), None);
    assert!(!controller.select_index(0));
}

#[test]
fn resizing_commands_preserves_selection_and_restores_it_after_zero() {
    let mut controller = command_controller(3);
    controller.move_selection(SelectionMove::Next);
    assert!(controller.set_result_limit(1));
    assert_eq!(
        controller.selected_command(),
        Some(CommandId::OpenVolumeMixer)
    );
    assert!(controller.set_result_limit(0));
    assert_eq!(controller.selected_command(), None);
    assert!(controller.set_result_limit(2));
    assert_eq!(controller.selected_index(), Some(0));
    assert_eq!(controller.selected_command(), Some(CommandId::OpenSettings));
}

#[test]
fn zero_visible_results_disable_calculation_actions() {
    let mut controller = SearchController::new(0, SearchUsage::default());
    assert!(controller.insert_text("1+2"));
    assert_eq!(controller.mode(), SearchMode::Calculator);
    assert_eq!(controller.selected_index(), None);
    assert_eq!(controller.selected_calculation(), None);
}

#[test]
fn beginning_without_a_generation_does_not_retain_an_old_catalog_version() {
    let mut controller = SearchController::new(3, SearchUsage::default());
    controller.begin(Some(100), SearchCatalog::default());
    controller.begin(None, SearchCatalog::default());
    assert_eq!(controller.catalog_generation(), None);
    assert!(controller.refresh_catalog(1, SearchCatalog::default()));
}
