//! Only the sign-in shell may change the shared Windows work area.
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use lotus_core::settings::DockSettings;
use lotus_dock::appbar::AppBarLayout;
use lotus_ui::geometry::DpiScale;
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
    reservation: Reservation,
}

/// Physical pixels reserved by Lotus, relative to the monitor so the lease
/// follows it when another display disconnects or changes the virtual origin.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Reservation {
    strip: i32,
    margin: i32,
}

impl Reservation {
    fn area(self, bounds: ScreenArea) -> ScreenArea {
        ScreenArea {
            left: bounds.left.saturating_add(self.margin),
            top: bounds.top.saturating_add(self.margin),
            right: bounds.right.saturating_sub(self.margin),
            bottom: bounds
                .bottom
                .saturating_sub(self.strip)
                .saturating_sub(self.margin),
        }
    }

    // A different appbar may have taken an edge since publication. Only
    // release edges that still match our last successful reservation.
    fn release(self, bounds: ScreenArea, mut work: ScreenArea) -> ScreenArea {
        let owned = self.area(bounds);
        if work.left == owned.left {
            work.left = bounds.left;
        }
        if work.top == owned.top {
            work.top = bounds.top;
        }
        if work.right == owned.right {
            work.right = bounds.right;
        }
        if work.bottom == owned.bottom {
            work.bottom = bounds.bottom;
        }
        work
    }

    fn plan(mut self, bounds: ScreenArea, mut free: ScreenArea) -> (ScreenArea, Self) {
        // Reclaim an identical reservation after a dock restart. Never add
        // margins on top of another appbar or take its bottom strip.
        if free == self.area(bounds) {
            return (free, self);
        }
        let strip_top = bounds.bottom.saturating_sub(self.strip);
        if free.bottom != bounds.bottom && free.bottom != strip_top {
            return (free, Self::default());
        }
        free.bottom = strip_top;
        let target = self.area(bounds);
        if free.left != bounds.left
            || free.top != bounds.top
            || free.right != bounds.right
            || target.width() <= 0
            || target.height() <= 0
        {
            self.margin = 0;
            return (free, self);
        }
        (target, self)
    }
}

#[derive(Clone, Copy)]
struct Desired {
    primary_size: Option<(u32, u32)>,
    dock_height: u32,
    bottom_offset: u32,
    all_monitors: bool,
    auto_hide: bool,
    margin: u32,
}

type LayoutResult = Result<Option<AppBarLayout>, Box<dyn std::error::Error>>;

impl Desired {
    fn reservation(
        self,
        screen: Display,
    ) -> Result<Reservation, Box<dyn std::error::Error>> {
        let dpi = screen.dpi()?;
        let strip = self.layout(screen, dpi)?.map_or(0, |layout| {
            screen.bounds.bottom - layout.reserved_rect().top
        });
        let margin = dpi.physical_i32(self.margin);
        Ok(Reservation { strip, margin })
    }

    fn layout(self, screen: Display, dpi: DpiScale) -> LayoutResult {
        if self.auto_hide || (!screen.is_primary() && !self.all_monitors) {
            return Ok(None);
        }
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
    tiling: bool,
}

impl WorkAreas {
    pub fn acquire(settings: &DockSettings, dock: &DockWindow) -> Option<Self> {
        let parent = Supervisor::inherited()?;
        if !parent.active_sign_in() {
            return None;
        }
        // The choice takes effect at sign-in. Editing the preference alone
        // must never shrink the Windows Snap session already in progress.
        let mut result = Self {
            publisher: None,
            tiling: super::host::replaces_snap(),
        };
        result.sync(settings, dock);
        Some(result)
    }

    pub fn sync(&mut self, settings: &DockSettings, dock: &DockWindow) {
        let desired = Desired {
            primary_size: dock.client_size().ok(),
            dock_height: settings.dock_height(),
            bottom_offset: settings.bottom_offset,
            all_monitors: settings.show_on_all_monitors,
            auto_hide: settings.auto_hide_dock,
            margin: if self.tiling {
                settings.tile_margin
            } else {
                0
            },
        };
        dock.set_tile_margin(desired.margin);
        if self.publisher.is_none() && (!desired.auto_hide || desired.margin != 0) {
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
                    let Ok(dpi) = screen.dpi() else {
                        continue;
                    };
                    let Ok(Some(layout)) = desired.layout(screen, dpi) else {
                        continue;
                    };
                    if dock.work_area(screen, dpi).bottom != layout.reserved_rect().top {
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
        let requested =
            match desired.map_or(Ok(Reservation::default()), |d| d.reservation(screen)) {
                Ok(reservation) => reservation,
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
        let existing = leases.iter().position(|l| l.key == key);
        let free = existing.map_or(screen.work_area, |i| {
            leases[i]
                .reservation
                .release(screen.bounds, screen.work_area)
        });
        let (target, reservation) = requested.plan(screen.bounds, free);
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
        if reservation != Reservation::default() {
            leases.push(Lease { key, reservation });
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

#[test]
fn maximize_margin_follows_the_dock_and_releases_only_owned_edges() {
    let rect = |left, top, right, bottom| ScreenArea {
        left,
        top,
        right,
        bottom,
    };
    for (bounds, strip, dpi, expected) in [
        (rect(0, 0, 1024, 768), 64, 96, rect(12, 12, 1012, 692)),
        (
            rect(-1080, -360, 0, 1560),
            80,
            120,
            rect(-1065, -345, -15, 1465),
        ),
        (
            rect(1920, 0, 4480, 1440),
            0,
            144,
            rect(1938, 18, 4462, 1422),
        ),
    ] {
        let margin = DpiScale::from_system(dpi).physical_i32(12);
        let request = Reservation { strip, margin };
        let (work, lease) = request.plan(bounds, bounds);
        assert_eq!(work, expected);
        assert_eq!(request.plan(bounds, work), (work, lease));
        assert_eq!(lease.release(bounds, work), bounds);
        let foreign = ScreenArea {
            bottom: work.bottom - 40,
            ..work
        };
        let free = lease.release(bounds, foreign);
        assert_eq!(
            free,
            ScreenArea {
                bottom: foreign.bottom,
                ..bounds
            }
        );
        assert_eq!(request.plan(bounds, free), (free, Reservation::default()));
        let no_margin = Reservation { strip, margin: 0 };
        assert_eq!(
            no_margin.plan(bounds, bounds).0,
            ScreenArea {
                bottom: bounds.bottom - strip,
                ..bounds
            }
        );
    }
}
