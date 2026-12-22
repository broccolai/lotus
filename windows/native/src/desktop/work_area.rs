//! Only the sign-in shell may change the shared Windows work area.
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use lotus_core::settings::DockSettings;
use lotus_dock::appbar::AppBarLayout;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::{
    DISPLAY_DEVICE_ACTIVE, DISPLAY_DEVICEW, EnumDisplayDevicesW, GetMonitorInfoW,
    MONITORINFO, MONITORINFOEXW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EDD_GET_DEVICE_INTERFACE_NAME, MSG, PM_QS_SENDMESSAGE, PeekMessageW, SPI_SETWORKAREA,
    SPIF_SENDCHANGE, SystemParametersInfoW,
};
use windows::core::PCWSTR;

use super::host::Supervisor;
use crate::window::DockWindow;
use crate::window::display::{Display, ScreenArea, all_displays};

// Coordinates can change when another display goes to sleep. Match the
// physical output where possible, falling back to geometry for virtual screens.
#[derive(PartialEq, Eq)]
enum MonitorKey {
    Device(Vec<u16>),
    Bounds(ScreenArea),
}

fn monitor_key(screen: Display) -> MonitorKey {
    let mut info = MONITORINFOEXW {
        monitorInfo: MONITORINFO {
            cbSize: u32::try_from(size_of::<MONITORINFOEXW>())
                .expect("monitor info fits DWORD"),
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: MONITORINFO is the first field and cbSize covers the extended buffer.
    if !unsafe { GetMonitorInfoW(screen.monitor(), &raw mut info.monitorInfo) }.as_bool() {
        return MonitorKey::Bounds(screen.bounds);
    }
    let mut device = DISPLAY_DEVICEW {
        cb: u32::try_from(size_of::<DISPLAY_DEVICEW>()).expect("display device fits DWORD"),
        ..Default::default()
    };
    for index in 0.. {
        // SAFETY: the GDI name is terminated and User32 copies into our live buffer.
        if !unsafe {
            EnumDisplayDevicesW(
                PCWSTR(info.szDevice.as_ptr()),
                index,
                &raw mut device,
                EDD_GET_DEVICE_INTERFACE_NAME,
            )
        }
        .as_bool()
        {
            break;
        }
        if device.StateFlags.contains(DISPLAY_DEVICE_ACTIVE) && device.DeviceID[0] != 0 {
            return MonitorKey::Device(
                device
                    .DeviceID
                    .split(|c| *c == 0)
                    .next()
                    .unwrap_or_default()
                    .to_vec(),
            );
        }
    }
    MonitorKey::Bounds(screen.bounds)
}

struct Lease {
    key: MonitorKey,
    inset: i32,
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
        if !settings.auto_hide_dock
            && let Err(error) = result.update(settings, dock, |screen, target| {
                publish_area(screen, target, None)
            })
        {
            crate::diagnostics::record_message("desktop.work_area", &error.to_string());
        }
        Some(result)
    }

    pub fn sync(&mut self, settings: &DockSettings, dock: &DockWindow) {
        if !settings.show_on_all_monitors {
            // Even a failed refresh must retire the old replica placements.
            // Keep the leases themselves until Windows accepts each release.
            dock.set_secondary_reservations(Vec::new());
        }
        if let Err(error) = self.update(settings, dock, |_, area| set_area(area)) {
            crate::diagnostics::record_message("desktop.work_area", &error.to_string());
        }
    }

    fn update(
        &mut self,
        settings: &DockSettings,
        dock: &DockWindow,
        reserve: impl Fn(Display, ScreenArea) -> windows::core::Result<()>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut secondary = Vec::new();
        let mut release_error = None;
        let mut displays = all_displays()?;
        if !settings.show_on_all_monitors && !self.0.is_empty() {
            // Release the former primary before any fallible DPI, sizing or
            // placement work on its replacement. Enumeration order can vary.
            displays.sort_by_key(|screen| screen.is_primary());
        }
        for screen in displays {
            let key = monitor_key(screen);
            // Keep disconnected monitors until they return. Relinquish ownership
            // if another application changed the bottom edge in the meantime.
            self.0
                .retain(|l| l.key != key || l.owns(screen.bounds, screen.work_area));
            let existing = self.0.iter().position(|lease| lease.key == key);
            if settings.auto_hide_dock
                || (!screen.is_primary() && !settings.show_on_all_monitors)
            {
                if let Some(index) = existing {
                    match set_area(original(screen)) {
                        Ok(()) => {
                            self.0.swap_remove(index);
                        }
                        Err(error) => release_error = Some(error),
                    }
                }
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
            // Never shrink an unrelated bottom reservation. An identical strip
            // can remain after the supervisor replaces a crashed child.
            if existing.is_none()
                && screen.work_area.bottom != screen.bounds.bottom
                && screen.work_area != target
            {
                continue;
            }
            if screen.work_area != target {
                reserve(screen, target)?;
            }
            let lease = Lease {
                key,
                inset: screen.bounds.bottom - target.bottom,
            };
            if let Some(index) = existing {
                self.0[index] = lease;
            } else {
                self.0.push(lease);
            }
            if screen.is_primary() {
                dock.apply_appbar_layout(layout, settings)?;
            } else {
                secondary.push((screen.bounds, layout.reserved_rect()));
            }
        }
        if settings.auto_hide_dock {
            dock.clear_appbar_ownership();
            dock.refresh_placement(settings)?;
        } else {
            dock.set_secondary_reservations(secondary);
        }
        if let Some(error) = release_error {
            return Err(error.into());
        }
        Ok(())
    }
}

impl Lease {
    fn owns(&self, bounds: ScreenArea, work: ScreenArea) -> bool {
        bounds.bottom.saturating_sub(work.bottom) == self.inset
    }
}

fn original(screen: Display) -> ScreenArea {
    ScreenArea {
        bottom: screen.bounds.bottom,
        ..screen.work_area
    }
}

impl Drop for WorkAreas {
    fn drop(&mut self) {
        if self.0.is_empty() {
            return;
        }
        if let Ok(displays) = all_displays() {
            // Share a single budget across monitors, well within the supervisor stop grace.
            let deadline = Instant::now() + Duration::from_secs(1);
            for screen in displays {
                let key = monitor_key(screen);
                if !self
                    .0
                    .iter()
                    .any(|l| l.key == key && l.owns(screen.bounds, screen.work_area))
                {
                    continue;
                }
                if let Err(error) = publish_area(screen, original(screen), Some(deadline)) {
                    crate::diagnostics::record_message(
                        "desktop.work_area.release",
                        &error.to_string(),
                    );
                }
            }
        }
    }
}

// Windows can publish the new rectangle long before the synchronous
// WM_SETTINGCHANGE broadcast returns. Keep the real system notification,
// but hold startup and shutdown only until the requested geometry is visible.
fn publish_area(
    display: Display,
    area: ScreenArea,
    stop_deadline: Option<Instant>,
) -> windows::core::Result<()> {
    let (send, result) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("lotus-work-area".into())
        .spawn(move || {
            let _ = send.send(set_area(area));
        })
        .map_err(|error| {
            windows::core::Error::new(windows::Win32::Foundation::E_FAIL, error.to_string())
        })?;

    loop {
        match result.recv_timeout(Duration::from_millis(8)) {
            Ok(status) => return status,
            Err(RecvTimeoutError::Disconnected) => {
                return Err(windows::Win32::Foundation::E_FAIL.into());
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
        if display.has_work_area(area) {
            crate::diagnostics::record_diagnostic(
                "desktop.work_area",
                if stop_deadline.is_some() {
                    "release observed"
                } else {
                    "reservation observed"
                },
            );
            return Ok(());
        }
        if stop_deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            return Err(windows::core::Error::new(
                windows::Win32::Foundation::E_FAIL,
                "Work area release not observed before shutdown",
            ));
        }
        // The dock itself may receive a synchronous message. Dispatch sent
        // messages only, leaving queued input for the regular message loop.
        let mut message = MSG::default();
        unsafe {
            let _ = PeekMessageW(&raw mut message, None, 0, 0, PM_QS_SENDMESSAGE);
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
    // The first-frame timing report never runs if a broadcast stalls startup.
    let started = Instant::now();
    crate::diagnostics::record_diagnostic("desktop.work_area", "broadcast begin");
    // Windows copies the rectangle synchronously. No profile or registry write.
    let result = unsafe {
        SystemParametersInfoW(
            SPI_SETWORKAREA,
            0,
            Some((&raw mut rect).cast()),
            SPIF_SENDCHANGE,
        )
    };
    crate::diagnostics::record_diagnostic(
        "desktop.work_area",
        &format!(
            "broadcast_ms={} ok={}",
            started.elapsed().as_millis(),
            result.is_ok()
        ),
    );
    result
}
