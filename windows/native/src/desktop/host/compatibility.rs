//! Read-only snapshot of the release prerequisites. Never authorize activation
//! from a snapshot. The original point-of-use checks remain mandatory.
use windows::core::GUID;

use super::verified::{self, Image};
use super::{desktop_view, native_trial, windows_directory};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Capability {
    DesktopView,
    Material,
    NativeTrial,
    DailyServices,
    DesktopSetup,
}

#[derive(Debug)]
pub enum Finding {
    ImageChanged {
        file: &'static str,
        actual: [u8; 32],
    },
    ImageUnavailable {
        file: &'static str,
        error: std::io::Error,
    },
    RegistrationChanged {
        file: &'static str,
        class: GUID,
    },
    RegistrationUnavailable {
        file: &'static str,
        class: GUID,
        error: String,
    },
    SymbolCache(String),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Requirement {
    Desktop,
    Material,
    Controller,
    Symbols,
}

#[derive(Debug)]
pub struct Assessment(Vec<(Requirement, Finding)>);

impl Assessment {
    /// An empty iterator means the static prerequisites matched at inspection time.
    pub fn findings(&self, capability: Capability) -> impl Iterator<Item = &Finding> {
        use Requirement::{Controller, Desktop, Material, Symbols};
        self.0.iter().filter_map(move |(requirement, finding)| {
            let needed = match capability {
                Capability::DesktopView => *requirement == Desktop,
                Capability::Material => *requirement == Material,
                Capability::NativeTrial => matches!(requirement, Material | Controller),
                Capability::DailyServices => {
                    matches!(requirement, Material | Controller | Symbols)
                }
                Capability::DesktopSetup => true,
            };
            needed.then_some(finding)
        })
    }
}

/// Run off the UI thread. Reads each image once and checks the local cache
/// even if a DLL changed. An unavailable Windows directory fails the whole scan.
pub fn assess() -> std::io::Result<Assessment> {
    let system = windows_directory()?.join("System32");
    let mut report = Vec::new();
    let desktop = Image {
        file: "shell32.dll",
        digest: desktop_view::SHELL32,
    };
    for (image, classes, scope) in [
        (desktop, &[][..], Requirement::Desktop),
        (
            verified::TWINUI,
            verified::TWINUI_CLASSES,
            Requirement::Material,
        ),
        (
            verified::PCSHELL,
            verified::PCSHELL_CLASSES,
            Requirement::Material,
        ),
        (
            native_trial::PROVIDER,
            native_trial::PROVIDER_CLASSES,
            Requirement::Controller,
        ),
    ] {
        let file = image.file;
        let path = system.join(file);
        match verified::image_digest(&path) {
            Ok(actual) if actual == image.digest => {}
            Ok(actual) => report.push((scope, Finding::ImageChanged { file, actual })),
            Err(error) => report.push((scope, Finding::ImageUnavailable { file, error })),
        }
        for &class in classes {
            let finding = match verified::registered(&class, file, &path) {
                Ok(true) => continue,
                Ok(false) => Finding::RegistrationChanged { file, class },
                Err(error) => Finding::RegistrationUnavailable {
                    file,
                    class,
                    error: error.to_string(),
                },
            };
            let requirement = if verified::MATERIAL_TWINUI.contains(&class)
                || verified::MATERIAL_PCSHELL.contains(&class)
            {
                Requirement::Material
            } else {
                Requirement::Controller
            };
            report.push((requirement, finding));
        }
    }
    if let Err(error) = nickel_uwu::verify_symbol_cache() {
        report.push((Requirement::Symbols, Finding::SymbolCache(error)));
    }
    Ok(Assessment(report))
}
