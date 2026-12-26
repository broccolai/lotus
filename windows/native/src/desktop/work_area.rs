//! Only the sign-in shell may change the shared Windows work area.
use std::sync::{Arc, Mutex, mpsc};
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

#[derive(Clone, Copy)]
struct Desired {
    primary_size: Option<(u32, u32)>,
    dock_height: u32,
    bottom_offset: u32,
    all_monitors: bool,
    auto_hide: bool,
}

type LayoutResult = Result<Option<AppBarLayout>, Box<dyn std::error::Error>>;

impl Desired {
    fn layout(self, screen: Display) -> LayoutResult {
        if self.auto_hide || (!screen.is_primary() && !self.all_monitors) {
            return Ok(None);
        }
        let dpi = screen.dpi()?;
        let (width, height) = if screen.is_primary() {
            self.primary_size.ok_or("Dock size unavailable")?
        } else {
            (1, dpi.physical(self.dock_height))
        };
        Ok(Some(AppBarLayout::new(
            screen.bounds.into(),
            width,
            height,
            self.bottom_offset,
            dpi.dpi(),
        )?))
    }
}

enum Request {
    Update(Desired),
    Stop(mpsc::Sender<()>),
}

// One replaceable request. Never hold the lock over a Windows call, including
// the broadcast that can synchronously call back into the dock.
type Pending = Arc<Mutex<Option<Request>>>;

struct Publisher {
    pending: Pending,
    worker: std::thread::Thread,
}

impl Publisher {
    fn start() -> std::io::Result<Self> {
        let pending = Pending::default();
        let requests = Arc::clone(&pending);
        let worker = std::thread::Builder::new()
            .name("lotus-work-area".into())
            .spawn(move || run(&requests))?;
        Ok(Self {
            pending,
            worker: worker.thread().clone(),
        })
    }

    fn submit(&self, request: Request) {
        *self.pending.lock().unwrap() = Some(request);
        self.worker.unpark();
    }
}

pub struct WorkAreas {
    publisher: Option<Publisher>,
}

impl WorkAreas {
    pub fn acquire(settings: &DockSettings, dock: &DockWindow) -> Option<Self> {
        let parent = Supervisor::inherited()?;
        if !parent.active_sign_in() {
            return None;
        }
        let mut result = Self { publisher: None };
        if !settings.auto_hide_dock {
            result.sync(settings, dock);
        }
        Some(result)
    }

    pub fn sync(&mut self, settings: &DockSettings, dock: &DockWindow) {
        let desired = Desired {
            primary_size: dock.client_size().ok(),
            dock_height: settings.dock_height(),
            bottom_offset: settings.bottom_offset,
            all_monitors: settings.show_on_all_monitors,
            auto_hide: settings.auto_hide_dock,
        };
        if self.publisher.is_none() && !desired.auto_hide {
            match Publisher::start() {
                Ok(worker) => self.publisher = Some(worker),
                Err(error) => crate::diagnostics::record_error("desktop.work_area", &error),
            }
        }
        if let Some(worker) = &self.publisher {
            worker.submit(Request::Update(desired));
        }

        // WM_SETTINGCHANGE queues another sync after publication. Only place
        // against a strip already visible to Windows, never a queued request.
        if desired.auto_hide {
            dock.clear_appbar_ownership();
            if let Err(error) = dock.refresh_placement(settings) {
                crate::diagnostics::record_error("desktop.work_area", &error);
            }
            return;
        }
        let mut secondary = Vec::new();
        match all_displays() {
            Ok(displays) => {
                for screen in displays {
                    let Ok(Some(layout)) = desired.layout(screen) else {
                        continue;
                    };
                    if screen.work_area.bottom != layout.reserved_rect().top {
                        continue;
                    }
                    if screen.is_primary() {
                        if let Err(error) = dock.apply_appbar_layout(layout, settings) {
                            crate::diagnostics::record_error("desktop.work_area", &error);
                        }
                    } else {
                        secondary.push((screen.bounds, layout.reserved_rect()));
                    }
                }
            }
            Err(error) => crate::diagnostics::record_error("desktop.work_area", &error),
        }
        dock.set_secondary_reservations(secondary);
    }
}

fn run(pending: &Pending) {
    let mut leases = Vec::new();
    loop {
        let request = pending.lock().unwrap().take();
        match request {
            None => std::thread::park(),
            Some(Request::Update(desired)) => {
                reconcile(&mut leases, Some(desired), pending);
            }
            Some(Request::Stop(done)) => {
                if !leases.is_empty() {
                    reconcile(&mut leases, None, pending);
                }
                let _ = done.send(());
                return;
            }
        }
    }
}

fn reconcile(leases: &mut Vec<Lease>, desired: Option<Desired>, pending: &Pending) {
    let mut displays = match all_displays() {
        Ok(displays) => displays,
        Err(error) => {
            crate::diagnostics::record_error("desktop.work_area", &error);
            return;
        }
    };
    if desired.is_some_and(|d| !d.all_monitors) {
        displays.sort_by_key(|screen| screen.is_primary());
    }
    for screen in displays {
        if pending.lock().unwrap().is_some() {
            return;
        }
        let layout = match desired.map_or(Ok(None), |d| d.layout(screen)) {
            Ok(layout) => layout,
            Err(error) => {
                crate::diagnostics::record_error("desktop.work_area", error.as_ref());
                continue;
            }
        };
        let key = monitor_key(screen);
        // A previous monitor's broadcast may have taken seconds. Recheck
        // geometry and ownership before using this snapshot.
        if !screen.has_work_area(screen.work_area) {
            continue;
        }
        let inset = screen.bounds.bottom.saturating_sub(screen.work_area.bottom);
        leases.retain(|l| l.key != key || l.inset == inset);
        let existing = leases.iter().position(|l| l.key == key);
        let bottom = layout.map_or(screen.bounds.bottom, |l| l.reserved_rect().top);
        // An identical strip can survive a crashed child. Leave any other
        // foreign bottom reservation alone, including at shutdown.
        if existing.is_none()
            && (layout.is_none() || (inset != 0 && screen.work_area.bottom != bottom))
        {
            continue;
        }
        let target = ScreenArea {
            bottom,
            ..screen.work_area
        };
        if pending.lock().unwrap().is_some() {
            return;
        }
        if target != screen.work_area
            && let Err(error) = set_area(target)
        {
            crate::diagnostics::record_error("desktop.work_area", &error);
            if !screen.has_work_area(target) {
                continue;
            }
        }
        // Account for the in-flight write even when superseded. The next
        // request (possibly Stop) must be able to undo it.
        if let Some(index) = existing {
            leases.swap_remove(index);
        }
        if layout.is_some() {
            leases.push(Lease {
                key,
                inset: screen.bounds.bottom - bottom,
            });
        }
    }
}

impl Drop for Publisher {
    fn drop(&mut self) {
        let (done, result) = mpsc::channel();
        self.submit(Request::Stop(done));
        let deadline = Instant::now() + Duration::from_secs(1);
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                crate::diagnostics::record_message(
                    "desktop.work_area.release",
                    "Worker still releasing work areas at shutdown",
                );
                return;
            }
            match result.recv_timeout(remaining.min(Duration::from_millis(8))) {
                Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => return,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            // Dispatch only sent messages so our own window cannot block SPI.
            let mut message = MSG::default();
            unsafe {
                let _ = PeekMessageW(&raw mut message, None, 0, 0, PM_QS_SENDMESSAGE);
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
    // Keep the real Windows notification even when a recipient is slow.
    let started = Instant::now();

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
