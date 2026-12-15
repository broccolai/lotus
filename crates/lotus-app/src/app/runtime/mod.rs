mod debug_snapshot;
mod dock_events;
mod message_loop;
mod popup_events;
mod presentation;
pub(super) use presentation::AutoHideTransition;
mod search_events;
mod settings_actions;
mod settings_commit;
mod settings_events;
mod settings_setup;
mod settings_support;
mod update_events;
mod window_events;
mod work;

pub(super) use message_loop::{flush_frame, run_message_loop};
pub(super) use presentation::{
    apply_fullscreen_visibility, present_dock_change, resize_surface,
};
