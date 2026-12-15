use std::path::PathBuf;
use std::{fs, io};

use lotus_framework_ui::desktop;
use lotus_framework_ui::iced::window::Screenshot;
use lotus_framework_ui::preview::{self, Preview};
use lotus_framework_ui::theme::{self, Preset};
use serde_json::json;

use super::{Atlas, AtlasRow, CATALOG, Native, StateSelection};

const HELP: &str = "component-preview [--component NAME] [--state NAME] [--backend tiny-skia|wgpu] [--theme graphite-rose|slate|charcoal|lotus|graphite|midnight|smoked] [--scale PERCENT] [--output PATH] [--web PATH] [--native] [--list]";

struct Options {
    component: Option<String>,
    state: Option<String>,
    backend: String,
    preset: Preset,
    scale: u8,
    output: PathBuf,
    web: Option<PathBuf>,
    native: bool,
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args().any(|arg| arg == "--native")
        && std::env::var_os("LOTUS_PREVIEW_NATIVE_CHILD").is_none()
    {
        let args = std::env::args().skip(1).collect::<Vec<_>>();
        let backend = args
            .windows(2)
            .find_map(|pair| (pair[0] == "--backend").then_some(pair[1].as_str()))
            .unwrap_or("tiny-skia");
        let status = std::process::Command::new(std::env::current_exe()?)
            .args(args.iter())
            .env("ICED_BACKEND", backend)
            .env("LOTUS_PREVIEW_NATIVE_CHILD", "1")
            .status()?;
        return if status.success() {
            Ok(())
        } else {
            Err(io::Error::other("native component preview failed").into())
        };
    }
    let Some(options) = options()? else {
        return Ok(());
    };
    let cases = selections(&options)?;
    fs::create_dir_all(&options.output)?;
    let theme = theme::preset(options.preset);
    let mut renderer = Preview::new(desktop::application_settings(), &options.backend)?;
    let checks = super::check_geometry(&renderer)?;
    let revision = source_revision();
    let mut entries = Vec::new();
    let mut atlas = Atlas::default();
    for (component, states) in cases {
        let mut images = Vec::new();
        let mut row = AtlasRow::default();
        let mut canvas = String::new();
        for selection in states {
            let result = renderer.capture(
                component.scene(selection),
                selection.input,
                &theme,
                options.scale,
            );
            let shot = result.map_err(|error| {
                io::Error::other(format!("{}/{}: {error}", component.name, selection.name))
            })?;
            if canvas.is_empty() {
                canvas = canvas_color(&shot);
            }
            let file = format!("{}-{}.png", component.name, selection.name);
            preview::write_png(&options.output.join(&file), &shot)?;
            images.push(json!({"state": selection.name, "file": file, "width": shot.size.width, "height": shot.size.height}));
            let label = format!("{} / {}", component.name, selection.name);
            let caption = atlas_caption(
                &mut renderer,
                &theme,
                &label,
                component.size.width,
                options.scale,
            )?;
            row.push(caption, shot);
        }
        entries.push(json!({
            "component": component.name, "logical_width": component.size.width,
            "logical_height": component.size.height, "images": images,
            "canvas":canvas
        }));
        atlas.push(row);
    }
    preview::write_png(
        &options.output.join("atlas.png"),
        &atlas.finish(options.scale),
    )?;
    let report = json!({"mode":"offscreen", "backend":renderer.backend(), "scale_percent": options.scale,
        "theme":options.preset.name(), "source_revision":revision, "geometry_checks":checks, "components":entries});
    fs::write(
        options.output.join("report.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    write_gallery(&options, &report)?;
    if options.native {
        let case = options.component.as_deref().unwrap_or("icon-action");
        let component = CATALOG
            .iter()
            .find(|component| component.name == case)
            .expect("validated component");
        let selection = options.state.as_deref().unwrap_or("rest");
        let state = component
            .states()
            .find(|state| state.name == selection)
            .expect("validated state");
        Native::run(
            component,
            state,
            &theme,
            &options.output,
            &options.backend,
            &revision,
        )?;
    }
    Ok(())
}

fn atlas_caption(
    renderer: &mut Preview,
    theme: &lotus_framework_ui::iced::Theme,
    label: &str,
    width: u32,
    scale: u8,
) -> io::Result<Screenshot> {
    use lotus_framework_ui::iced::widget::container;
    use lotus_framework_ui::iced::{Fill, Point, Size};
    renderer.capture(
        preview::Scene::<()> {
            content: container(theme::caption(label))
                .center_y(Fill)
                .padding([0, 6])
                .into(),
            size: Size::new(width, 20),
            pointer: Point::ORIGIN,
        },
        preview::State::Rest,
        theme,
        scale,
    )
}

fn options() -> io::Result<Option<Options>> {
    let mut options = Options {
        component: None,
        state: None,
        backend: "tiny-skia".into(),
        preset: Preset::GraphiteRose,
        scale: 100,
        output: PathBuf::from("target/component-preview"),
        native: false,
        web: None,
    };
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--help" | "-h" => {
                println!("{HELP}");
                return Ok(None);
            }
            "--list" => {
                for component in CATALOG {
                    println!(
                        "{}: {}",
                        component.name,
                        component
                            .states()
                            .map(|state| state.name)
                            .collect::<Vec<_>>()
                            .join(", ")
                    );
                }
                return Ok(None);
            }
            "--native" => options.native = true,
            _ => {
                let value = args.next().ok_or_else(|| invalid(&flag))?;
                match flag.as_str() {
                    "--component" => options.component = Some(value),
                    "--state" => options.state = Some(value),
                    "--backend" if matches!(value.as_str(), "tiny-skia" | "wgpu") => {
                        options.backend = value;
                    }
                    "--theme" => options.preset = parse_theme(&value)?,
                    "--scale" => {
                        options.scale = value
                            .parse::<u8>()
                            .ok()
                            .filter(|scale| *scale >= 50)
                            .ok_or_else(|| invalid(&value))?;
                    }
                    "--output" => options.output = value.into(),
                    "--web" => options.web = Some(value.into()),
                    _ => return Err(invalid(&flag)),
                }
            }
        }
    }
    if options.native {
        options
            .component
            .get_or_insert_with(|| "icon-action".into());
        options.state.get_or_insert_with(|| "rest".into());
        if options
            .state
            .as_deref()
            .is_some_and(|state| matches!(state, "hover" | "press" | "focus"))
        {
            return Err(io::Error::other(
                "native reference captures rest, selected/on/off or disabled",
            ));
        }
    }
    Ok(Some(options))
}

fn parse_theme(value: &str) -> io::Result<Preset> {
    Preset::ALL
        .into_iter()
        .find(|preset| preset.name().to_ascii_lowercase().replace(' ', "-") == value)
        .ok_or_else(|| invalid(value))
}

fn invalid(value: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        format!("Invalid argument: {value}\n{HELP}"),
    )
}

fn selections(
    options: &Options,
) -> io::Result<Vec<(&'static super::Component, Vec<StateSelection>)>> {
    let cases: Vec<_> = CATALOG
        .iter()
        .filter(|component| {
            options
                .component
                .as_deref()
                .is_none_or(|name| component.name == name)
        })
        .filter_map(|component| {
            let states: Vec<_> = component
                .states()
                .filter(|state| {
                    options
                        .state
                        .as_deref()
                        .is_none_or(|name| state.name == name)
                })
                .collect();
            (!states.is_empty()).then_some((component, states))
        })
        .collect();
    if cases.is_empty() {
        return Err(io::Error::other(
            "No component and state match. Use --list to see the catalog.",
        ));
    }
    Ok(cases)
}

fn source_revision() -> String {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../runtime-manifest.json");
    if let Some(revision) = fs::read(manifest)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|value| value["revision"].as_str().map(str::to_owned))
    {
        return revision;
    }
    let directory = env!("CARGO_MANIFEST_DIR");
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .arg("-C")
            .arg(directory)
            .args(args)
            .output()
            .ok()
            .filter(|output| output.status.success())
    };
    let expected_root = std::path::Path::new(directory).join("../..");
    let is_checkout = expected_root.join(".git").exists();
    if !is_checkout {
        return "unknown (unversioned source)".into();
    }
    let Some(output) = git(&["rev-parse", "HEAD"]) else {
        return "unknown".into();
    };
    let revision = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if git(&["status", "--porcelain", "-uno"])
        .is_some_and(|output| !output.stdout.is_empty())
    {
        format!("{revision} (working tree modified)")
    } else {
        revision
    }
}

fn canvas_color(shot: &Screenshot) -> String {
    let [r, g, b, ..] = shot.rgba[..] else {
        unreachable!("empty capture")
    };
    format!("rgb({r} {g} {b})")
}

fn write_gallery(options: &Options, report: &serde_json::Value) -> io::Result<()> {
    use lotus_framework_core::theme::metrics as m;
    use lotus_framework_core::typography::{FONT_LICENSE, font_faces};

    let color = |ink: lotus_framework_ui::iced::Color| {
        let [r, g, b, _] = ink.into_rgba8();
        format!("rgb({r} {g} {b})")
    };
    for (name, font) in ["regular", "semibold"].into_iter().zip(font_faces()) {
        fs::write(options.output.join(format!("lotus-{name}.ttf")), font)?;
    }
    fs::write(options.output.join("InstrumentSans-OFL.txt"), FONT_LICENSE)?;
    if let Some(web) = &options.web {
        for file in ["lotus.js", "module.js"] {
            fs::copy(web.join(file), options.output.join(file))?;
        }
    }
    // Embed the data so the catalogue also works from a local file without a server.
    let tokens = json!({
        "Spacing": {"Unit":m::UNIT, "Gap":m::GAP, "Section":m::SECTION_GAP, "Inset":m::INSET},
        "Corners": {
            "Small":m::SMALL_RADIUS, "Control":m::CONTROL_RADIUS,
            "Panel":m::PANEL_RADIUS, "Workspace":m::WORKSPACE_RADIUS
        },
        "Controls":{"Compact":m::COMPACT_CONTROL,"Regular":m::CONTROL,"Large":m::LARGE_CONTROL}
    });
    let themes = Preset::ALL.map(|preset| {
        let colors = theme::preset(preset).palette();
        json!({"name":preset.name(), "accent":color(colors.primary),
            "ink":color(colors.text), "canvas":color(colors.background)})
    });
    let data = json!({
        "tokens": tokens,
        "themes": themes,
        "report": report,
        "native": options.native,
        "web": options.web.is_some()
    })
    .to_string()
    .replace('<', "\\u003c");
    let html = include_str!("gallery.html")
        .replace("/*DEMO_STYLE*/", include_str!("demo.css"))
        .replace("/*DEMOS*/", include_str!("demo.js"))
        .replace("/*CATALOGUE*/", &data);
    fs::write(options.output.join("index.html"), html)
}
