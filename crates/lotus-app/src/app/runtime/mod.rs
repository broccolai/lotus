mod debug_snapshot;
mod dock_events;
mod message_loop;
mod presentation;
pub(super) use presentation::{AutoHideFrame, AutoHideTransition};
mod settings_commit;
mod settings_events;
mod settings_support;
mod window_events;
mod work;

pub(super) use message_loop::{flush_frame, run_message_loop};
pub(super) use presentation::{
    apply_fullscreen_visibility, present_dock_change, resize_surface,
};
