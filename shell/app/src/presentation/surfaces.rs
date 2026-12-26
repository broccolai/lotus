use lotus_core::dock::DockItem;
use lotus_ui::frame::FramePass;
use lotus_windows::graphics::DeviceState;
use lotus_windows::window::DockWindow;

use crate::ShellRuntime;
use crate::error::AppError;
use crate::presentation::PresentationSurface;

impl ShellRuntime {
    pub(crate) fn prepare_input_presentations(
        &mut self,
        dock: &DockWindow,
        items: &[DockItem],
        graphics: &mut DeviceState,
    ) {
        let missing = self.lifecycle.input.prepare(std::time::Instant::now());
        if missing.search {
            self.applications.refresh_launcher_catalog_if_stale();
            let catalog = self
                .applications
                .launcher_catalog(items, &self.applied.hidden_executables);
            if let Err(error) =
                self.launcher
                    .prepare_presentation(catalog, dock.dpi(), graphics)
            {
                error.mark_graphics_lost(graphics);
                lotus_windows::diagnostics::record_error("search.prepare", &error);
            }
        }

        if missing.switcher
            && let Err(error) = self.switcher.prepare_presentation(graphics)
        {
            error.mark_graphics_lost(graphics);
            lotus_windows::diagnostics::record_error("alt_tab.prepare", &error);
        }
    }

    pub(crate) fn diagnostic_surface_masks(&self) -> (u32, u32, u32) {
        let states = [
            (
                PresentationSurface::Launcher.bit(),
                self.launcher.diagnostic_surface_state(),
            ),
            (
                PresentationSurface::ContextMenu.bit(),
                self.context_menu.diagnostic_surface_state(),
            ),
            (
                PresentationSurface::Switcher.bit(),
                self.switcher.diagnostic_surface_state(),
            ),
            (
                PresentationSurface::Status.bit(),
                self.status.diagnostic_surface_masks(),
            ),
            (
                PresentationSurface::Monitors.bit(),
                self.monitors.diagnostic_surface_masks(),
            ),
        ];
        states.into_iter().fold(
            (0, 0, 0),
            |(dirty, animating, visible), (bit, (is_dirty, is_animating, is_visible))| {
                (
                    dirty | (u32::from(is_dirty) * bit),
                    animating | (u32::from(is_animating) * bit),
                    visible | (u32::from(is_visible) * bit),
                )
            },
        )
    }

    pub(crate) fn surface_trim_deadline(&self) -> Option<std::time::Instant> {
        [
            self.launcher.surface_trim_deadline(),
            self.context_menu.surface_trim_deadline(),
            self.switcher.surface_trim_deadline(),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    pub(crate) fn render_frames(&mut self, pass: &mut FramePass) -> Result<(), AppError> {
        let now = pass.sampled_at();
        if popup_failed("search.trim", self.launcher.trim_hidden_surface(now))?
            || popup_failed("search.render", self.launcher.render_frame(pass))?
        {
            self.abandon_launcher();
        }
        if popup_failed("popup.render", self.context_menu.render_frame(pass))? {
            self.abandon_context_menu();
        }
        if popup_failed("alt_tab.trim", self.switcher.trim_hidden_surface(now))?
            || popup_failed(
                "alt_tab.render",
                self.switcher
                    .render_frame(pass, lotus_windows::window::reduced_motion()),
            )?
        {
            self.abandon_switcher();
        }
        self.status.render_frame(pass)?;
        self.monitors.render_frame(pass)?;
        self.lifecycle
            .input
            .set_ready(lotus_windows::input::InputReadiness {
                search: self.launcher.presentation_ready(),
                switcher: self.switcher.presentation_ready(),
            });
        Ok(())
    }

    fn abandon_context_menu(&mut self) {
        self.hide_context_menu();
        self.context_menu.discard_surface();
    }

    pub(crate) fn invalidate_surfaces(&mut self) {
        self.launcher.invalidate();
        self.context_menu.invalidate();
        self.switcher.invalidate();
        self.status.invalidate();
        self.monitors.invalidate();
    }

    pub(crate) fn recover_surfaces(
        &mut self,
        device: &lotus_windows::graphics::DeviceRecovery<'_>,
    ) -> Result<(), AppError> {
        if popup_failed("search.recover", self.launcher.recover_surface(device))? {
            self.abandon_launcher();
        }
        if popup_failed("popup.recover", self.context_menu.recover_surface(device))? {
            self.abandon_context_menu();
        }
        if popup_failed("alt_tab.recover", self.switcher.recover_surface(device))? {
            self.abandon_switcher();
        }
        self.status.recover_surfaces(device)?;
        self.monitors.recover_surfaces(device)
    }
}

// Device loss interrupts the entire pass. A local error only retires this popup.
fn popup_failed(
    operation: &'static str,
    result: Result<(), AppError>,
) -> Result<bool, AppError> {
    match result {
        Ok(()) => Ok(false),
        Err(
            error @ AppError::Surface(lotus_windows::graphics::SurfaceError::DeviceLost(_)),
        ) => Err(error),
        Err(error) => {
            lotus_windows::diagnostics::record_error(operation, &error);
            Ok(true)
        }
    }
}
