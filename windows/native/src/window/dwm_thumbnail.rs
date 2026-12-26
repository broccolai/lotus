use std::collections::HashMap;

use lotus_core::window::TrackedWindowKey;
use lotus_ui::geometry::PhysicalRect;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION,
    DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE, DwmRegisterThumbnail,
    DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
};

use crate::WindowHandle;

pub struct DwmThumbnailHost {
    destination: HWND,
    thumbnails: HashMap<TrackedWindowKey, DwmThumbnail>,
}

impl DwmThumbnailHost {
    pub fn new(destination: WindowHandle) -> Self {
        Self {
            destination: destination.raw(),
            thumbnails: HashMap::new(),
        }
    }

    pub fn reconcile(&mut self, previews: &[(TrackedWindowKey, PhysicalRect)]) {
        self.thumbnails.retain(|window, _| {
            previews.iter().any(|(candidate, _)| candidate == window)
                && crate::applications::window_tracker::is_live_tracked_window(*window)
        });

        for (window, bounds) in previews {
            if !crate::applications::window_tracker::is_live_tracked_window(*window) {
                continue;
            }
            self.thumbnails.entry(*window).or_default().present(
                self.destination,
                *window,
                *bounds,
            );
        }
    }

    pub fn presented(&self, key: TrackedWindowKey, bounds: PhysicalRect) -> bool {
        self.thumbnails.get(&key).is_some_and(|entry| {
            entry.registration.is_some() && entry.bounds == Some(bounds)
        })
    }

    pub fn clear(&mut self) {
        self.thumbnails.clear();
    }
}

#[derive(Default)]
struct DwmThumbnail {
    registration: Option<RegisteredThumbnail>,
    failures: u8,
    bounds: Option<PhysicalRect>,
}

impl DwmThumbnail {
    fn present(
        &mut self,
        destination: HWND,
        source: TrackedWindowKey,
        bounds: PhysicalRect,
    ) {
        // Only retry on a later presented frame. Leaving the page or hiding
        // the picker drops this budget along with the registration.
        if self.failures >= 3 {
            return;
        }
        let registration = self.registration.take().or_else(|| {
            crate::applications::window_tracker::with_live_tracked_window(
                source,
                |source| unsafe {
                    DwmRegisterThumbnail(destination, source)
                        .ok()
                        .map(RegisteredThumbnail)
                },
            )?
        });
        self.registration = registration.filter(|handle| handle.update(source, bounds));
        if self.registration.is_some() {
            self.bounds = Some(bounds);
            self.failures = 0;
        } else {
            self.failures += 1;
        }
    }
}

struct RegisteredThumbnail(isize);

impl RegisteredThumbnail {
    fn update(&self, source: TrackedWindowKey, bounds: PhysicalRect) -> bool {
        let properties = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION
                | DWM_TNP_VISIBLE
                | DWM_TNP_OPACITY
                | DWM_TNP_SOURCECLIENTAREAONLY,
            rcDestination: RECT {
                left: i32::try_from(bounds.min_x()).unwrap_or(i32::MAX),
                top: i32::try_from(bounds.min_y()).unwrap_or(i32::MAX),
                right: i32::try_from(bounds.max_x()).unwrap_or(i32::MAX),
                bottom: i32::try_from(bounds.max_y()).unwrap_or(i32::MAX),
            },
            opacity: u8::MAX,
            fVisible: true.into(),
            fSourceClientAreaOnly: false.into(),
            ..DWM_THUMBNAIL_PROPERTIES::default()
        };
        crate::applications::window_tracker::with_live_tracked_window(source, |_| unsafe {
            DwmUpdateThumbnailProperties(self.0, &raw const properties).is_ok()
        })
        .unwrap_or(false)
    }
}

impl Drop for RegisteredThumbnail {
    fn drop(&mut self) {
        let _ = unsafe { DwmUnregisterThumbnail(self.0) };
    }
}
