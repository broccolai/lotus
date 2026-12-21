//! One dependency map for use-time verification and read-only diagnostics.
//! Optional integrations never gate unrelated capabilities.
use windows::core::GUID;

use super::verified::{self, Image, Mismatch};
use super::windows_directory;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Capability {
    DesktopView,
    Material,
    NativeTrial,
    DailyServices,
    DesktopSetup,
    PackagedStartup,
    StartKey,
}

#[derive(Debug)]
pub enum Finding {
    ImageChanged {
        file: &'static str,
        actual: [u8; 32],
    },
    /// The revision-only comparison passed, but local trust was not established.
    CatalogUnverified {
        file: &'static str,
        actual: [u8; 32],
        error: String,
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
    StartupClassChanged(&'static str),
    StartupClassUnavailable {
        class: &'static str,
        error: String,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Requirement {
    Desktop,
    Material,
    Controller,
    Symbols,
    Startup,
    Kernel,
}

#[derive(Debug)]
pub struct Assessment(Vec<(Requirement, Finding)>);

impl Capability {
    fn needs(self, requirement: Requirement) -> bool {
        use Requirement::{Controller, Desktop, Kernel, Material, Startup, Symbols};
        match self {
            Self::DesktopView => requirement == Desktop,
            Self::Material => requirement == Material,
            Self::NativeTrial => matches!(requirement, Material | Controller),
            Self::DailyServices => matches!(requirement, Material | Controller | Symbols),
            Self::DesktopSetup => {
                matches!(requirement, Desktop | Material | Controller | Symbols)
            }
            Self::PackagedStartup => requirement == Startup,
            Self::StartKey => requirement == Kernel,
        }
    }

    /// Check only this feature's prerequisites, fresh at the point of use.
    pub(super) fn require(self) -> Result<(), Box<dyn std::error::Error>> {
        if let Some((_, failure)) = inspect(Some(self))?.0.into_iter().next() {
            return Err(failure.into());
        }
        Ok(())
    }
}

impl std::fmt::Display for Finding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ImageChanged { file, .. } => {
                write!(f, "Unverified Windows build for {file}")
            }
            Self::CatalogUnverified { file, error, .. } => {
                write!(f, "Cannot verify the servicing catalog for {file}: {error}")
            }
            Self::ImageUnavailable { file, error } => {
                write!(f, "Cannot verify {file}: {error}")
            }
            Self::RegistrationChanged { file, class } => {
                write!(f, "Unexpected registration for {file} ({class:?})")
            }
            Self::RegistrationUnavailable { file, class, error } => {
                write!(f, "Cannot verify {file} ({class:?}): {error}")
            }
            Self::StartupClassChanged(class) => {
                write!(f, "Unexpected registration for {class}")
            }
            Self::StartupClassUnavailable { class, error } => {
                write!(f, "Cannot verify {class}: {error}")
            }
            Self::SymbolCache(error) => f.write_str(error),
        }
    }
}

impl std::error::Error for Finding {}

impl Assessment {
    pub fn findings(&self, capability: Capability) -> impl Iterator<Item = &Finding> {
        self.0
            .iter()
            .filter_map(move |(scope, finding)| capability.needs(*scope).then_some(finding))
    }
}

/// Run off the UI thread. Never reuse a diagnostic snapshot for activation.
pub fn assess() -> std::io::Result<Assessment> {
    inspect(None)
}

fn inspect(request: Option<Capability>) -> std::io::Result<Assessment> {
    use Requirement::{Controller, Desktop, Kernel, Material, Startup, Symbols};
    let system = windows_directory()?.join("System32");
    let needed = |scope| request.is_none_or(|feature| feature.needs(scope));
    let mut report = Vec::new();

    for (scope, image) in [
        (Desktop, verified::SHELL32),
        (Material, verified::TWINUI),
        (Material, verified::PCSHELL),
        (Controller, verified::PROVIDER),
        (Startup, verified::APP_MODEL),
        (Kernel, verified::KERNEL),
    ] {
        if !needed(scope) {
            continue;
        }
        let file = image.file;
        let path = system.join(file);
        match verified::mismatch(&path, file, image.digest) {
            Ok(None) => {}
            Ok(Some(Mismatch::Catalog { actual, error })) => {
                report.push((
                    scope,
                    Finding::CatalogUnverified {
                        file,
                        actual,
                        error,
                    },
                ));
            }
            Ok(Some(Mismatch::Changed(actual))) => {
                report.push((scope, Finding::ImageChanged { file, actual }));
            }
            Err(error) => report.push((scope, Finding::ImageUnavailable { file, error })),
        }
        if scope == Startup {
            for class in [verified::STATICS, verified::ACTIVATOR] {
                let finding = match verified::winrt_registered(class, &path) {
                    Ok(true) => continue,
                    Ok(false) => Finding::StartupClassChanged(class),
                    Err(error) => Finding::StartupClassUnavailable {
                        class,
                        error: error.to_string(),
                    },
                };
                report.push((scope, finding));
            }
        }
    }

    for (scope, image, classes) in [
        (Material, verified::TWINUI, &[verified::MESSAGES][..]),
        (Material, verified::PCSHELL, &[verified::ACRYLIC]),
        (
            Controller,
            verified::TWINUI,
            &[
                verified::MONITORS,
                verified::HOOKS,
                verified::SETTINGS,
                verified::NOTIFICATIONS,
            ],
        ),
        (Controller, verified::PCSHELL, &[verified::ENVIRONMENT]),
        (
            Controller,
            verified::PROVIDER,
            &[verified::CONTROLLER, verified::BROKER_HOST],
        ),
    ] {
        if needed(scope) {
            for finding in registrations(&system, &image, classes) {
                report.push((scope, finding));
            }
        }
    }
    if needed(Symbols)
        && (request.is_none() || report.is_empty())
        && let Err(error) = nickel_uwu::verify_symbol_cache()
    {
        report.push((Symbols, Finding::SymbolCache(error)));
    }
    Ok(Assessment(report))
}

fn registrations<'a>(
    system: &std::path::Path,
    image: &Image,
    classes: &'a [GUID],
) -> impl Iterator<Item = Finding> + 'a {
    let file = image.file;
    let path = system.join(file);
    classes.iter().filter_map(move |&class| {
        match verified::registered(&class, file, &path) {
            Ok(true) => None,
            Ok(false) => Some(Finding::RegistrationChanged { file, class }),
            Err(error) => Some(Finding::RegistrationUnavailable {
                file,
                class,
                error: error.to_string(),
            }),
        }
    })
}
