use std::collections::BTreeSet;

use lotus_core::launcher_model::SelectionMove;
use lotus_core::search::{ApplicationEntry, SearchCatalog, SearchUsage};
use lotus_search::controller::{SearchController, SearchMode};
use lotus_search::scene::{LauncherResult, LauncherScene, PixelRect};
use lotus_ui::geometry::NonZeroPhysicalSize;
use lotus_ui::icon::Icon;
use lotus_ui::presentation::PresentationPrimitive;

type Scene = LauncherScene<u8>;

fn size(width: u32, height: u32) -> NonZeroPhysicalSize {
    NonZeroPhysicalSize::new(width, height).unwrap()
}

fn scene(controller: &SearchController, dpi: u32, available: NonZeroPhysicalSize) -> Scene {
    let results = if controller.is_command_mode() {
        controller
            .commands()
            .iter()
            .map(|entry| LauncherResult::command(entry.title, Icon::Embedded(0)))
            .collect()
    } else {
        controller
            .results()
            .iter()
            .map(|entry| LauncherResult::new(&entry.name))
            .collect()
    };
    let mut scene = Scene::new(
        dpi,
        controller.query(),
        controller.mode(),
        results,
        controller.selected_index(),
    )
    .unwrap();
    scene.set_available_size(Some(available));
    scene.set_result_viewport(controller.visible_start(), controller.total_results());
    scene
}

fn assert_inside(rectangle: PixelRect, available: NonZeroPhysicalSize) {
    assert!(rectangle.left <= available.width());
    assert!(rectangle.top <= available.height());
    assert!(rectangle.width <= available.width() - rectangle.left);
    assert!(rectangle.height <= available.height() - rectangle.top);
}

#[test]
fn high_dpi_small_work_area_keeps_every_application_reachable() {
    let available = size(1280, 600);
    let capacity = Scene::result_capacity(192, available);
    assert_eq!(capacity, 3);
    let mut controller = SearchController::new(capacity, SearchUsage::default());
    controller.begin(
        None,
        SearchCatalog::new((0..20).map(|index| {
            ApplicationEntry::new(
                format!("App {index:02}"),
                format!("app{index}.exe"),
                None,
            )
        })),
    );
    let mut visited = BTreeSet::new();
    for _ in 0..20 {
        visited.insert(controller.selected_entry().unwrap().launch_target.clone());
        let layout = scene(&controller, 192, available).layout();
        assert!(layout.size.width() <= available.width());
        assert!(layout.size.height() <= available.height());
        let index = layout.selected.unwrap();
        let row = layout.rows[index];
        assert_inside(row, available);
        assert_eq!(
            layout.hit_test_result(row.left + 1, row.top + 1),
            Some(index)
        );
        assert_eq!(layout.hit_test_result(1, layout.footer_separator.top), None);
        assert_inside(layout.scrollbar_thumb.unwrap(), available);
        controller.move_selection(SelectionMove::Next);
    }
    assert_eq!(visited.len(), 20);
}

#[test]
fn work_area_resize_preserves_command_selection_and_all_actions() {
    let small = size(600, 600);
    let mut controller = SearchController::new(8, SearchUsage::default());
    controller.begin(None, SearchCatalog::default());
    assert!(controller.insert_text(">"));
    let total = controller.total_results();
    let mut visited = BTreeSet::new();
    for _ in 0..total {
        let selected = controller.selected_command().unwrap();
        visited.insert(format!("{selected:?}"));
        controller.set_result_limit(Scene::result_capacity(192, small));
        assert_eq!(controller.selected_command(), Some(selected));
        let layout = scene(&controller, 192, small).layout();
        assert_eq!(layout.size.width(), small.width());
        assert_inside(layout.query, small);
        assert_inside(layout.rows[layout.selected.unwrap()], small);
        controller.set_result_limit(8);
        assert_eq!(controller.selected_command(), Some(selected));
        controller.move_selection(SelectionMove::Next);
    }
    assert_eq!(visited.len(), total);
}

#[test]
fn capacity_and_layout_agree_at_fractional_dpi() {
    for dpi in [96, 110, 120, 144, 168, 192, 240, 288] {
        for height in [400, 599, 600, 720, 1080] {
            let available = size(1280, height);
            let capacity = Scene::result_capacity(dpi, available);
            let results = (0..capacity)
                .map(|_| LauncherResult::<u8>::new("App"))
                .collect();
            let mut scene =
                Scene::new(dpi, "", SearchMode::Applications, results, Some(0)).unwrap();
            let natural = scene.desired_size();
            if capacity > 1 {
                assert!(natural.height() <= height);
            }
            scene.set_available_size(Some(available));
            let layout = scene.layout();
            assert!(layout.size.height() <= height);
            for row in layout.rows {
                assert_inside(row, available);
            }
            let extra = (0..=capacity)
                .map(|_| LauncherResult::<u8>::new("App"))
                .collect();
            let extra = Scene::new(dpi, "", SearchMode::Applications, extra, None).unwrap();
            assert!(extra.desired_size().height() > height);
        }
    }
}

#[test]
fn extremely_small_work_areas_keep_layout_and_hit_targets_bounded() {
    for available in [size(1, 1), size(20, 10), size(60, 100), size(100, 400)] {
        let mut scene = Scene::new(
            288,
            ">",
            SearchMode::Commands,
            vec![LauncherResult::command("Settings", Icon::Embedded(0))],
            Some(0),
        )
        .unwrap();
        scene.set_available_size(Some(available));
        let layout = scene.layout();
        for rectangle in [
            layout.query,
            layout.footer_separator,
            layout.footer_label,
            layout.footer_time,
        ]
        .into_iter()
        .chain(layout.rows)
        .chain(layout.row_surfaces)
        .chain(layout.row_contents)
        .chain(layout.row_icon_cells)
        .chain(layout.row_icons.into_iter().flatten())
        .chain(layout.row_texts)
        .chain(layout.action_badges.into_iter().flatten())
        {
            assert_inside(rectangle, available);
        }
        assert_eq!(scene.layout().hit_test_result(0, available.height()), None);
        let presentation = scene.render_presentation(0);
        for primitive in presentation.primitives {
            let bounds = match primitive {
                PresentationPrimitive::PopClip => continue,
                PresentationPrimitive::PushClip { bounds }
                | PresentationPrimitive::FillRoundedRect { bounds, .. }
                | PresentationPrimitive::StrokeRoundedRect { bounds, .. }
                | PresentationPrimitive::Text { bounds, .. }
                | PresentationPrimitive::WrappedText { bounds, .. }
                | PresentationPrimitive::TextCaret { bounds, .. }
                | PresentationPrimitive::Icon { bounds, .. } => bounds,
            };
            assert!(bounds.left >= 0.0 && bounds.top >= 0.0);
            assert!(bounds.right <= f32::from(u16::try_from(available.width()).unwrap()));
            assert!(bounds.bottom <= f32::from(u16::try_from(available.height()).unwrap()));
            assert!(bounds.width() >= 0.0 && bounds.height() >= 0.0);
        }
    }
}

#[test]
fn releasing_work_area_constraints_restores_the_normal_width() {
    let mut scene = Scene::new(
        192,
        "",
        SearchMode::Applications,
        vec![LauncherResult::new("App")],
        Some(0),
    )
    .unwrap();
    let natural = scene.desired_size();
    scene.set_available_size(Some(size(600, 600)));
    assert_eq!(scene.desired_size().width(), 600);
    assert!(scene.set_hovered(Some(0)));
    scene.set_available_size(None);
    assert_eq!(scene.desired_size(), natural);
    assert_eq!(scene.hovered(), None);
}
