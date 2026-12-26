//! Fail the atlas build when a production composition violates its layout contract.
use std::io;

use lotus_framework_core::theme::metrics::{CONTROL, GAP};
use lotus_framework_ui::iced::advanced::layout::Node;
use lotus_framework_ui::iced::widget::Id;
use lotus_framework_ui::iced::{Element, Size};
use lotus_framework_ui::icons::Icon;
use lotus_framework_ui::preview::Preview;
use lotus_framework_ui::{layout, theme};

fn near(role: &str, actual: f32, expected: f32) -> io::Result<()> {
    if (actual - expected).abs() < 0.05 {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "{role} expected {expected} DIP, measured {actual} DIP"
        )))
    }
}

// Ignore transparent, single-child wrappers. A changed slot count must fail
// explicitly so a removed control cannot silently disappear from the report.
fn slots<'a, const N: usize>(role: &str, mut node: &'a Node) -> io::Result<&'a [Node; N]> {
    while let [child] = node.children() {
        node = child;
    }
    node.children().try_into().map_err(|_| {
        io::Error::other(format!(
            "{role} expected {N} slots, found {}",
            node.children().len()
        ))
    })
}

fn search(preview: &Preview, width: f32, selected: u8) -> io::Result<()> {
    let toolbar =
        lotus_framework_ui::ui::search("Find a piece", "", Id::new("geometry"), |_| ())
            .choices(
                [(0, "Sets"), (1, "Accessories"), (2, "Saved")],
                selected,
                |_| (),
            );
    let node = preview.measure(toolbar.into(), Size::new(width, 96.0));
    let [field, choices] = slots("search and choices", &node)?;
    if width < 400.0 {
        near("stacked input width", field.size().width, width)?;
        near("stacked choices top", choices.bounds().y, CONTROL + GAP)?;
        return near(
            "stacked toolbar height",
            node.size().height,
            2.0 * CONTROL + GAP,
        );
    }
    near("toolbar height", node.size().height, CONTROL)?;
    near("field height", field.size().height, CONTROL)?;
    near("choice height", choices.size().height, CONTROL)?;
    near("choice top", choices.bounds().y, field.bounds().y)?;
    near("search gap", choices.bounds().x - field.bounds().width, GAP)?;
    near(
        "trailing edge",
        choices.bounds().x + choices.size().width,
        width,
    )?;
    if field.size().width < 120.0 {
        return Err(io::Error::other("search field lost its usable width"));
    }
    Ok(())
}

fn heading(preview: &Preview, count: usize) -> io::Result<()> {
    let content: Element<'_, ()> = layout::counted_heading(Icon::Layers, "Sets", count);
    let node = preview.measure(content, Size::new(300.0, 48.0));
    let [label, number] = slots("counted heading", &node)?;
    let [_, text] = slots("heading icon and text", label)?;
    near(
        "heading count center",
        number.bounds().center_y(),
        label.bounds().y + text.bounds().center_y(),
    )?;
    near(
        "heading count gap",
        number.bounds().x - label.size().width,
        GAP,
    )
}

fn columns(preview: &Preview, width: f32) -> io::Result<()> {
    let measure = |label: &str, amount: &str| {
        let content: Element<'_, ()> = layout::quantity_columns(
            theme::body(label),
            theme::quantity("0 / 15"),
            theme::quantity("15"),
            theme::quantity(amount),
        );
        preview.measure(content, Size::new(width, 48.0))
    };
    let head = measure("Materials", "Total");
    let row = measure(
        "A long material name that should use only the remaining space",
        "85,521,970",
    );
    let header = slots::<4>("material header", &head)?;
    let cells = slots::<4>("material row", &row)?;
    for (title, cell) in header.iter().zip(cells) {
        near("column start", cell.bounds().x, title.bounds().x)?;
        near("column width", cell.size().width, title.size().width)?;
    }
    near(
        "last column edge",
        cells[3].bounds().x + cells[3].size().width,
        width,
    )
}

fn detail_rows(preview: &Preview, width: f32) -> io::Result<()> {
    let measure = |name: &str| {
        let row: Element<'_, ()> = layout::value_row(name, theme::quantity("85,521,970"));
        preview.measure(row, Size::new(width, 64.0))
    };
    let short = measure("Cost");
    let long = measure("A very long material name with a value that must stay visible");
    for node in [&short, &long] {
        let [label, value] = slots("detail row", node)?;
        near("detail height", node.size().height, CONTROL)?;
        near(
            "detail trailing inset",
            value.bounds().x + value.size().width,
            width - 2.0 * GAP,
        )?;
        near("detail gap", value.bounds().x - label.size().width, GAP)?;
        near(
            "detail alignment",
            label.bounds().center_y(),
            value.bounds().center_y(),
        )?;
    }
    Ok(())
}

fn tools(preview: &Preview, width: f32) -> io::Result<()> {
    let toolbar = lotus_framework_ui::ui::search("Search", "", Id::new("tools"), |_| ())
        .choices([(0, "Closest"), (1, "Ready"), (2, "Browse")], 0, |_| ())
        .picker("picker", "All categories", false, ())
        .toggle("Stats only", true, Some(()));
    let node = preview.measure(toolbar.into(), Size::new(width, 200.0));
    let [field, group] = slots("catalogue toolbar", &node)?;
    let controls = slots::<3>("catalogue utilities", group)?;
    near("catalogue field", field.size().height, CONTROL)?;
    for control in controls {
        near("catalogue control height", control.size().height, CONTROL)?;
        let rect = control.bounds();
        if rect.x < 0.0
            || rect.x + rect.width > group.size().width + 0.05
            || rect.y + rect.height > group.size().height + 0.05
        {
            return Err(io::Error::other(format!(
                "utility outside toolbar at {width} DIP"
            )));
        }
    }
    if width < 400.0 {
        near("narrow toolbar gap", group.bounds().y, CONTROL + GAP)?;
        near("narrow toolbar width", field.size().width, width)?;
    } else {
        near(
            "regular toolbar alignment",
            group.bounds().y,
            field.bounds().y,
        )?;
    }
    Ok(())
}

fn commands(preview: &Preview) -> io::Result<()> {
    use lotus_framework_core::theme::metrics::{LARGE_CONTROL, ROW_ACTION_WIDTH};
    use lotus_framework_ui::controls::{ActionHeight, ActionWidth, Button};
    let available = Size::new(320.0, 128.0);
    // Placement provides defaults. Explicit dimensions must survive either order.
    let sized = || {
        Button::new("Open", ())
            .width(ActionWidth::Row)
            .height(ActionHeight::Large)
    };
    for button in [
        sized().toggle(true),
        sized().on_artwork(),
        Button::new("Open", ())
            .toggle(true)
            .width(ActionWidth::Row)
            .height(ActionHeight::Large),
        Button::new("Open", ())
            .on_artwork()
            .width(ActionWidth::Row)
            .height(ActionHeight::Large),
    ] {
        let size = preview.measure(button.view(), available).size();
        near("explicit action width", size.width, ROW_ACTION_WIDTH)?;
        near("explicit action height", size.height, LARGE_CONTROL)?;
    }
    for name in [
        "primary-button",
        "destructive-button",
        "labeled-button",
        "text-button",
        "busy-action",
    ] {
        let mut initial = None;
        for (done, running) in [(false, false), (true, false), (false, true), (true, true)]
        {
            let button = super::sample_button(
                name,
                Some(()),
                done,
                running,
                name == "labeled-button",
            );
            let size = preview.measure(button, available).size();
            near(name, size.width, *initial.get_or_insert(size.width))?;
            near(name, size.height, CONTROL)?;
        }
    }
    let mut idle = None;
    for (running, message) in [(false, Some(())), (true, Some(())), (false, None)] {
        let command = Button::<()>::new("Save", message)
            .primary()
            .busy("Saving changes", running);
        let node = preview.measure(command.view(), available);
        let width = *idle.get_or_insert(node.size().width);
        near("busy action width", node.size().width, width)?;
        near("busy action height", node.size().height, CONTROL)?;
        let group = layout::command_group(
            Button::new("Save", message)
                .primary()
                .busy("Saving changes", running),
            Some(Button::<()>::new("Cancel", ())),
        );
        let node = preview.measure(group, available);
        let [first, second] = slots("command group", &node)?;
        near(
            "paired action height",
            first.size().height,
            second.size().height,
        )?;
        near(
            "paired action gap",
            second.bounds().x - first.size().width,
            GAP,
        )?;
        near(
            "paired action inset",
            second.bounds().x + second.size().width,
            available.width - 2.0 * GAP,
        )?;
    }
    Ok(())
}

fn editing(preview: &Preview) -> io::Result<()> {
    use lotus_framework_ui::fields;
    for value in ["", "40", "99999999999999999999"] {
        let node = preview.measure(
            layout::actions([
                fields::labeled_amount("Credits", value, Id::new("credits"), |_| ()),
                fields::labeled_amount("Balance", "10", Id::new("balance"), |_| ()),
            ]),
            Size::new(288.0, 128.0),
        );
        let [left, right] = slots("amount pair", &node)?;
        near("equal amount widths", left.size().width, right.size().width)?;
        near("amount edge", right.bounds().x + right.size().width, 288.0)?;
        let table = preview.measure(
            fields::table_amount("Quote", value, |_| ()),
            Size::new(116.0, 64.0),
        );
        near("table amount width", table.size().width, 116.0)?;
        near("table amount height", table.size().height, CONTROL)?;
    }
    Ok(())
}

// Inspect the child, not the fixed-size scene. Changes in the scene's outer
// dimensions alone cannot detect a control jumping inside its frame.
fn stable_controls(preview: &Preview) -> io::Result<()> {
    for fixture in super::CATALOG
        .iter()
        .filter(|fixture| fixture.size == super::STANDARD)
    {
        let mut bounds = None;
        for state in fixture.states() {
            let scene = fixture.scene(state);
            let size = Size::new(
                f32::from(u16::try_from(scene.size.width).expect("fixture width")),
                f32::from(u16::try_from(scene.size.height).expect("fixture height")),
            );
            let node = preview.measure(scene.content, size);
            let rect = node
                .children()
                .first()
                .ok_or_else(|| io::Error::other(fixture.name))?
                .bounds();
            let first = *bounds.get_or_insert(rect);
            near(fixture.name, rect.width, first.width)?;
            near(fixture.name, rect.height, first.height)?;
            near(fixture.name, rect.center_x(), size.width / 2.0)?;
            near(fixture.name, rect.center_y(), size.height / 2.0)?;
        }
    }
    Ok(())
}

fn vertical_pair<'a>(
    role: &str,
    node: &'a Node,
) -> io::Result<(f32, &'a Node, &'a Node, f32)> {
    let mut content = node;
    let mut y = 0.0;
    while let [child] = content.children() {
        y += child.bounds().y;
        content = child;
    }
    let [first, last] = slots(role, content)?;
    let bottom = node.size().height - y - last.bounds().y - last.size().height;
    Ok((y + first.bounds().y, first, last, bottom))
}

fn targets(preview: &Preview) -> io::Result<()> {
    for selected in [false, true] {
        let available = Size::new(310.0, 160.0);
        let trigger = lotus_framework_ui::popup::icon_trigger(
            "options",
            Icon::Options,
            "Options",
            selected,
            (),
        );
        let node = preview.measure(trigger, available);
        near("icon target width", node.size().width, CONTROL)?;
        near("icon target height", node.size().height, CONTROL)?;
        for caption in ["Equipment", "Ring 1", ""] {
            let tile = layout::artwork_tile(
                Icon::ShoppingBag.glyph(),
                caption,
                selected,
                (),
                Id::new("tile"),
            );
            let node = preview.measure(tile, available);
            near("tile target width", node.size().width, 80.0)?;
            near("tile target height", node.size().height, 96.0)?;
            let (top, _, _, bottom) = vertical_pair("tile content", &node)?;
            near("tile top inset", top, GAP)?;
            near("tile bottom inset", bottom, GAP)?;
        }
    }
    Ok(())
}

fn balanced_rows(preview: &Preview) -> io::Result<()> {
    use lotus_framework_ui::iced::widget::Space;
    use lotus_framework_ui::{settings, typography};

    let available = Size::new(180.0, 160.0);
    for selected in [false, true] {
        let card = settings::palette_choice(
            "Slate",
            theme::Preset::Slate.palette(),
            selected,
            Some(()),
        );
        let node = preview.measure(card, available);
        // The selected marker overlays the sample, outside the caption row.
        let card = if selected {
            let [card, _marker] = slots("selected palette", &node)?;
            card
        } else {
            &node
        };
        let (top, sample, caption, bottom) = vertical_pair("palette card", card)?;
        near(
            "palette caption height",
            caption.size().height,
            theme::TextRole::Caption.metrics().1,
        )?;
        near(
            "palette caption gap",
            caption.bounds().y - sample.bounds().y - sample.size().height,
            GAP,
        )?;
        near("palette top inset", top, 12.0)?;
        near("palette caption inset", bottom, top)?;

        let row = layout::progress_row(
            layout::ProgressRow::<()> {
                title: "Pet".into(),
                value: layout::ProgressValue::Complete,
                color: typography::ReadoutColor::Fixed(
                    lotus_framework_ui::iced::Color::WHITE,
                ),
                selected,
                context: None,
            },
            layout::ProgressRowOptions::default()
                .artwork(Space::new().width(CONTROL).height(CONTROL)),
        );
        let node = preview.measure(row, available);
        let (top, line, _, bottom) = vertical_pair("pet progress", &node)?;
        near("pet artwork height", line.size().height, CONTROL)?;
        near("pet row inset", top, 5.0)?;
        near("pet track bottom", bottom, top)?;
    }
    Ok(())
}

fn pages(preview: &Preview, size: Size) -> io::Result<()> {
    use lotus_framework_ui::iced::widget::Space;
    use lotus_framework_ui::workspace;
    let block = |height| -> Element<'static, ()> { Space::new().height(height).into() };
    for height in [40.0, 1500.0] {
        let page = workspace::Table::new(block(24.0), block(height), Id::new("table"))
            .with_summary(block(height), workspace::Summary::Canvas);
        let node = preview.measure(page, size);
        let [summary, table] = slots("summary and table", &node)?;
        near("summary width", summary.size().width, 280.0)?;
        near(
            "table outside edge",
            table.bounds().x + table.size().width,
            size.width,
        )?;
        near("table height", table.size().height, size.height)?;
        let board = workspace::Table::new(block(24.0), block(height), Id::new("board"))
            .with_tools(block(CONTROL), block(40.0));
        let node = preview.measure(board, size);
        let [list, detail] = slots("board inspector", &node)?;
        near("board fraction", list.size().width, size.width * 0.6)?;
        near("board inspector height", detail.size().height, size.height)?;
        let pair = workspace::Table::new(block(24.0), block(height), Id::new("rows"))
            .with_detail(
                Some(block(40.0)),
                workspace::Inspector::Shared(Id::new("detail")),
            );
        let node = preview.measure(pair, size);
        let [list, divider, detail] = slots("companion", &node)?;
        near("companion divider", divider.size().width, 1.0)?;
        near(
            "companion proportion",
            list.size().width,
            1.5 * detail.size().width,
        )?;
        let pair = workspace::inspector(block(40.0), block(40.0), 300.0);
        let node = preview.measure(pair, size);
        let [list, _, _] = slots("fixed inspector", &node)?;
        near("fixed list width", list.size().width, 300.0)?;
        let page = workspace::selection_page(
            block(CONTROL),
            workspace::comparison_surface(block(height), Id::new("compare")),
        );
        let node = preview.measure(page, size);
        let [selector, comparison] = slots("selection page", &node)?;
        near(
            "fixed selector",
            selector.size().height,
            CONTROL + 2.0 * lotus_framework_core::theme::metrics::INSET,
        )?;
        near(
            "comparison bottom",
            comparison.bounds().y + comparison.size().height,
            size.height,
        )?;
    }
    Ok(())
}

pub fn check_geometry(preview: &Preview) -> io::Result<Vec<&'static str>> {
    for width in [504.0, 664.0, 912.0] {
        for selected in 0..3 {
            search(preview, width, selected)?;
        }
        columns(preview, width)?;
    }
    search(preview, 300.0, 0)?;
    for width in [256.0, 300.0, 904.0] {
        detail_rows(preview, width)?;
        tools(preview, width)?;
    }
    for count in [1, 77, 1_608] {
        heading(preview, count)?;
    }
    for size in [Size::new(984.0, 568.0), Size::new(1064.0, 668.0)] {
        pages(preview, size)?;
    }
    for count in [0, 1, 8] {
        let rows = (0..count).map(|_| theme::body("Studio review").into());
        let schedule: Element<'_, ()> =
            lotus_framework_ui::patterns::briefing::scrolling_section(
                lotus_framework_ui::icons::Icon::Clock,
                "Upcoming",
                rows,
                "No upcoming events",
                None,
            );
        let size = Size::new(428.0, 184.0);
        let node = preview.measure(schedule, size);
        let [heading, _, _] = slots("schedule", &node)?;
        near("schedule height", node.size().height, size.height)?;
        near("schedule heading", heading.size().height, CONTROL)?;
    }
    for width in [80.0, 279.0, 280.0, 440.0] {
        for count in [0, 1, 3, 8] {
            let plan =
                lotus_framework_core::overlay::CountdownLayout::adaptive(count, width);
            let grid = preview
                .measure(super::reminder_grid(width, count), Size::new(width, 1024.0));
            let [w, h] = plan.size();
            near("caption width", grid.size().width, w)?;
            near("caption height", grid.size().height, h)?;
        }
    }
    commands(preview)?;
    editing(preview)?;
    targets(preview)?;
    balanced_rows(preview)?;
    stable_controls(preview)?;
    Ok(vec![
        "schedule heading",
        "reminder window bounds",
        "page layouts",
        "command groups",
        "control bounds and centering",
        "amount fields",
        "icon and tile targets",
        "palette and pet row spacing",
        "search and choices",
        "counted headings",
        "quantity columns",
        "detail rows",
        "catalogue tools",
    ])
}
