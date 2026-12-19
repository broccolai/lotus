//! Per-window taskbar requests, reduced only when projecting a grouped button.
use lotus_ui::icon::RasterIcon;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum State {
    Error,
    Paused,
    Normal,
    Indeterminate,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Progress {
    pub state: State,
    pub fraction: u16,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Activity {
    pub progress: Option<Progress>,
    pub overlay: Option<(u64, RasterIcon)>,
    pub attention: bool,
}

impl Activity {
    pub const EMPTY: Self = Self {
        progress: None,
        overlay: None,
        attention: false,
    };

    pub fn group<'a>(windows: impl Iterator<Item = &'a Self>, show_badges: bool) -> Self {
        let mut result = Self::EMPTY;
        for window in windows {
            // State priority first, then the least complete window. The latest
            // overlay wins independently, so clearing it reveals the prior one.
            if let Some(progress) = window.progress {
                result.progress =
                    Some(result.progress.map_or(progress, |old| old.min(progress)));
            }
            if show_badges
                && let Some((seq, icon)) = &window.overlay
                && result.overlay.as_ref().is_none_or(|(old, _)| old < seq)
            {
                result.overlay = Some((*seq, icon.clone()));
            }
            result.attention |= window.attention;
        }
        result
    }
}
