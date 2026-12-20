//! Protocol between the dock and its Settings process.

#![forbid(unsafe_code)]

mod apps;
mod draft;

use std::io::{self, BufRead, Read, Write};

pub use apps::{
    APP_QUERY_LIMIT, APP_THUMBNAIL_SIDE, AppIssue, AppPage, AppRequest, AppRow,
    AppThumbnail, AppThumbnails,
};
pub use draft::DraftError;
pub use lotus_core::settings::{
    DockZone, GeneralOptions, InterfaceFont, SearchOptions, SetupOptions, StatusOptions,
    TaskbarOptions, UpdateChannel,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

pub const FIRST_RUN: &str = "--first-run";
pub const ARGUMENT: &str = "--lotus-settings-v2";
pub const EXECUTABLE: &str = "lotus-settings.exe";
// One page can carry eight base64-encoded 32 × 32 RGBA thumbnails.
const MAX_FRAME_BYTES: u64 = 48 * 1024;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Color(pub [u8; 4]);

impl Color {
    pub const fn rgb(red: u8, green: u8, blue: u8) -> Self {
        Self([red, green, blue, u8::MAX])
    }

    pub fn hex(self) -> String {
        let Self([red, green, blue, alpha]) = self;
        if alpha == u8::MAX {
            format!("#{red:02X}{green:02X}{blue:02X}")
        } else {
            format!("#{red:02X}{green:02X}{blue:02X}{alpha:02X}")
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        let value = value.strip_prefix('#')?;
        if !matches!(value.len(), 6 | 8)
            || !value.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return None;
        }
        let rgba = u32::from_str_radix(value, 16).ok()?;
        let rgba = if value.len() == 6 {
            (rgba << 8) | 0xff
        } else {
            rgba
        };
        Some(Self(rgba.to_be_bytes()))
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Appearance {
    pub background: Color,
    pub accent: Color,
    pub foreground: Color,
    pub acrylic: bool,
    pub opacity: f64,
    pub corner_radius: u32,
    pub font: String,
}

impl From<&lotus_core::settings::DockSettings> for Appearance {
    fn from(settings: &lotus_core::settings::DockSettings) -> Self {
        Self {
            background: Color::parse(&settings.background_color)
                .unwrap_or(Color::rgb(0x11, 0x14, 0x1a)),
            accent: Color::parse(&settings.accent_color)
                .unwrap_or(Color::rgb(0xf5, 0xa5, 0xa5)),
            foreground: Color::parse(&settings.foreground_color)
                .unwrap_or(Color::rgb(0xf7, 0xf8, 0xfb)),
            acrylic: settings.use_acrylic,
            opacity: settings.background_opacity,
            corner_radius: settings.corner_radius,
            font: settings.interface_font.label().to_owned(),
        }
    }
}

impl Default for Appearance {
    fn default() -> Self {
        Self::from(&lotus_core::settings::DockSettings::default())
    }
}

impl Appearance {
    /// Keep local edits while adopting fresh saved values for untouched controls.
    #[must_use]
    pub fn rebase(self, baseline: &Self, current: Self) -> Self {
        Self {
            background: edited(self.background, &baseline.background, current.background),
            accent: edited(self.accent, &baseline.accent, current.accent),
            foreground: edited(self.foreground, &baseline.foreground, current.foreground),
            acrylic: edited(self.acrylic, &baseline.acrylic, current.acrylic),
            opacity: edited(self.opacity, &baseline.opacity, current.opacity),
            corner_radius: edited(
                self.corner_radius,
                &baseline.corner_radius,
                current.corner_radius,
            ),
            font: edited(self.font, &baseline.font, current.font),
        }
    }
}

fn edited<T: PartialEq>(next: T, baseline: &T, current: T) -> T {
    if &next == baseline {
        current
    } else {
        next
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct SettingsSnapshot {
    pub general: GeneralOptions,
    pub mascot: MascotSelection,
    pub appearance: Appearance,
    pub taskbar: TaskbarOptions,
    pub status: StatusOptions,
    pub search: SearchOptions,
}

impl SettingsSnapshot {
    /// Keep edits across pages and refresh untouched fields after a conflict.
    #[must_use]
    pub fn rebase(self, baseline: &Self, current: Self) -> Self {
        Self {
            general: self.general.rebase(baseline.general, current.general),
            mascot: edited(self.mascot, &baseline.mascot, current.mascot),
            appearance: self
                .appearance
                .rebase(&baseline.appearance, current.appearance),
            taskbar: self.taskbar.rebase(baseline.taskbar, current.taskbar),
            status: self.status.rebase(baseline.status, current.status),
            search: self.search.rebase(baseline.search, current.search),
        }
    }
}

/// An opaque identity for the dock's saved or newly imported image.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum MascotSelection {
    Default,
    Custom(u64),
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum MascotPick {
    Selected(MascotSelection),
    Canceled,
    Unavailable,
    Failed,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct SettingsChange {
    pub baseline: SettingsSnapshot,
    pub next: SettingsSnapshot,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub enum Request {
    Apply(Box<SettingsChange>),
    ChooseMascot,
    Apps(AppRequest),
    Update(UpdateAction),
    Support(SupportAction),
    Setup(SetupAction),
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct SetupAction {
    pub baseline: SetupOptions,
    pub next: SetupOptions,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub enum SetupOutcome {
    Saved,
    Conflict(SetupOptions),
    Busy,
    Failed,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum SupportAction {
    RepairWelcome,
    ExportSettings,
    ExportDiagnostics,
    RestartIntegration,
    Reset,
    FinishReset,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum SupportOutcome {
    WelcomeRepaired,
    Exported,
    Canceled,
    Recovered,
    Degraded,
    Unavailable,
    BringToFront,
    Busy,
    Failed,
    Restarting,
    RestartRequired,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum UpdateAction {
    Check,
    Install,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum UpdateState {
    Disabled,
    Enabled,
    Preparing {
        schedule: UpdateSchedule,
        progress: u8,
    },
    Scheduled(UpdateSchedule),
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum UpdateSchedule {
    Settings,
    SettingsAndSignIn,
    RestartRequested,
    RestartAndSignIn,
    NextSignIn,
    RestartFailed,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum UpdateOutcome {
    Current,
    Available { schedule: UpdateSchedule },
    Scheduled(UpdateSchedule),
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum UpdateIssue {
    AlreadyScheduled,
    Busy,
    Unavailable,
    OfferExpired,
    CheckFailed,
    DownloadFailed,
    InstallFailed,
}

/// Which desktop services the running dock can actually provide.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum DesktopMode {
    Shell,
    #[default]
    Preview,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub enum Reply {
    Opened {
        settings: SettingsSnapshot,
        version: String,
        updates: UpdateState,
        desktop_mode: DesktopMode,
        #[serde(default)]
        welcome_repair: bool,
        setup: Option<SetupOptions>,
    },
    Applied(SettingsSnapshot),
    Conflict(SettingsSnapshot),
    MascotPicked(MascotPick),
    MascotExpired,
    Apps(AppPage),
    AppThumbnails(AppThumbnails),
    OpenApp(u64),
    UpdateProgress(u8),
    Update(Result<UpdateOutcome, UpdateIssue>),
    Support(SupportOutcome),
    Setup(SetupOutcome),
    DockPreview(DockPreview),
    Busy,
    SaveFailed,
    Activate,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum DockPart {
    Apps = 1,
    Media = 2,
    Status = 4,
}

impl DockPart {
    pub const ALL: [Self; 3] = [Self::Apps, Self::Media, Self::Status];

    pub const fn zone(self, options: SetupOptions) -> DockZone {
        match self {
            Self::Apps => options.dock_zone,
            Self::Media => options.media_zone,
            Self::Status => options.system_status_zone,
        }
    }

    pub const fn included(self, parts: u8) -> bool {
        parts & self as u8 != 0
    }
}

/// A bounded, lossless sample from the dock's own renderer. Never a desktop capture.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct DockPreview {
    pub parts: u8,
    pub dividers: [Option<u32>; 2],
    pub inset: u32,
    pub bottom: u32,
    png: String,
}

impl DockPreview {
    pub fn new(
        parts: u8,
        dividers: [Option<u32>; 2],
        inset: u32,
        bottom: u32,
        bytes: &[u8],
    ) -> Option<Self> {
        use base64::Engine as _;
        (bytes.len() <= 35 * 1024).then(|| Self {
            parts,
            dividers,
            inset,
            bottom,
            png: base64::engine::general_purpose::STANDARD.encode(bytes),
        })
    }

    pub fn png(&self) -> Option<Vec<u8>> {
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD
            .decode(&self.png)
            .ok()
    }
}

pub fn read<T: DeserializeOwned>(input: &mut impl BufRead) -> io::Result<Option<T>> {
    let mut frame = Vec::new();
    if input.take(MAX_FRAME_BYTES).read_until(b'\n', &mut frame)? == 0 {
        return Ok(None);
    }
    if frame.pop() != Some(b'\n') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "incomplete Settings message",
        ));
    }
    serde_json::from_slice(&frame)
        .map(Some)
        .map_err(io::Error::other)
}

pub fn write<T: Serialize>(output: &mut impl Write, value: &T) -> io::Result<()> {
    let mut frame = serde_json::to_vec(value)?;
    if frame.len() >= usize::try_from(MAX_FRAME_BYTES).expect("frame size fits usize") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Settings message exceeds the frame limit",
        ));
    }
    frame.push(b'\n');
    output.write_all(&frame)?;
    output.flush()
}
