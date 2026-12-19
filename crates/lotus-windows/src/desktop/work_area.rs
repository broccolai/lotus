//! Only the sign-in shell may change the shared Windows work area.
use lotus_core::settings::DockSettings;
use lotus_dock::appbar::AppBarLayout;
use windows::Win32::Foundation::RECT;
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_SETWORKAREA, SPIF_SENDCHANGE, SystemParametersInfoW,
};

use super::host::Supervisor;
use crate::platform::windows::display::{ScreenArea, all_displays};
use crate::window::DockWindow;

struct Lease {
    bounds: ScreenArea,
    applied: ScreenArea,
}

#[derive(Default)]
pub struct WorkAreas(Vec<Lease>);

impl WorkAreas {
    pub fn acquire(settings: &DockSettings, dock: &DockWindow) -> Option<Self> {
        let parent = Supervisor::inherited()?;
        if !parent.active_sign_in() {
            return None;
        }
        let mut result = Self::default();
        // A new lease has nothing to restore. PrimaryDock already placed the
        // unreserved window, but keep the owner for later settings changes.
        if !settings.auto_hide_dock {
            result.sync(settings, dock);
        }
        Some(result)
    }

    pub fn sync(&mut self, settings: &DockSettings, dock: &DockWindow) {
        if let Err(error) = self.update(settings, dock) {
            crate::diagnostics::record_message("desktop.work_area", &error.to_string());
        }
    }

    fn update(
        &mut self,
        settings: &DockSettings,
        dock: &DockWindow,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let displays = all_displays()?;
        self.0.retain(|lease| {
            let Some(screen) = displays
                .iter()
                .find(|d| d.bounds == lease.bounds && d.work_area == lease.applied)
            else {
                return false;
            };
            if settings.auto_hide_dock
                || (!screen.is_primary() && !settings.show_on_all_monitors)
            {
                return set_area(lease.original()).is_err();
            }
            true
        });
        if settings.auto_hide_dock {
            dock.clear_appbar_ownership();
            dock.refresh_placement(settings)?;
            return Ok(());
        }
        let mut secondary = Vec::new();
        for screen in displays {
            if !screen.is_primary() && !settings.show_on_all_monitors {
                continue;
            }
            let dpi = screen.dpi()?;
            let (width, height) = if screen.is_primary() {
                dock.client_size()?
            } else {
                (1, dpi.physical(settings.dock_height()))
            };
            let layout = AppBarLayout::new(
                screen.bounds.into(),
                width,
                height,
                settings.bottom_offset,
                dpi.dpi(),
            )?;
            let target = ScreenArea {
                bottom: layout.reserved_rect().top,
                ..screen.work_area
            };
            let existing = self.0.iter_mut().find(|l| l.bounds == screen.bounds);
            // Never shrink an unrelated bottom reservation. An identical strip
            // can remain after the supervisor replaces a crashed child.
            if existing.is_none()
                && screen.work_area.bottom != screen.bounds.bottom
                && screen.work_area != target
            {
                continue;
            }
            if screen.work_area != target {
                set_area(target)?;
            }
            if let Some(lease) = existing {
                lease.applied = target;
            } else {
                self.0.push(Lease {
                    bounds: screen.bounds,
                    applied: target,
                });
            }
            if screen.is_primary() {
                dock.apply_appbar_layout(layout, settings)?;
            } else {
                secondary.push((screen.bounds, layout.reserved_rect()));
            }
        }
        dock.set_secondary_reservations(secondary);
        Ok(())
    }
}

impl Lease {
    fn original(&self) -> ScreenArea {
        ScreenArea {
            bottom: self.bounds.bottom,
            ..self.applied
        }
    }
}

impl Drop for WorkAreas {
    fn drop(&mut self) {
        if let Ok(displays) = all_displays() {
            for lease in &self.0 {
                if displays
                    .iter()
                    .any(|d| d.bounds == lease.bounds && d.work_area == lease.applied)
                {
                    let _ = set_area(lease.original());
                }
            }
        }
    }
}

fn set_area(area: ScreenArea) -> windows::core::Result<()> {
    let mut rect = RECT {
        left: area.left,
        top: area.top,
        right: area.right,
        bottom: area.bottom,
    };
    // Windows copies the rectangle synchronously. No profile or registry write.
    unsafe {
        SystemParametersInfoW(
            SPI_SETWORKAREA,
            0,
            Some((&raw mut rect).cast()),
            SPIF_SENDCHANGE,
        )
    }
}
