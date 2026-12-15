mod reservation;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use lotus_core::settings::DockSettings;
use reservation::AppBars;
use thiserror::Error;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    PostMessageW, PostThreadMessageW, RegisterWindowMessageW, WM_NULL,
};
use windows::core::w;

use crate::NativeError;
use crate::exclusive_taskbar::{
    ExclusiveTaskbarError, ExclusiveTaskbarGuard, ExclusiveTaskbarStart,
};
use crate::explorer_bridge::ExplorerBridgeLease;
use crate::messages::FULLSCREEN_NOTIFICATION as FULLSCREEN_NOTIFICATION_MESSAGE;
use crate::taskbar_state::{TaskbarStateError, TaskbarStateGuard};
use crate::window::DockWindow;

const TASKBAR_REFRESH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);
static TASKBAR_CREATED_MESSAGE: AtomicU32 = AtomicU32::new(0);
static RECOVERY_QUEUED: AtomicBool = AtomicBool::new(false);
static RECOVERY_WAKE_FAILED: AtomicBool = AtomicBool::new(false);
static RECOVERY_SOURCE: AtomicU32 = AtomicU32::new(0);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ShellIntegrationHealth {
    Disabled,
    Starting,
    Healthy,
    Degraded,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ShellRecoverySource {
    Startup,
    TaskbarCreated,
    Settings,
    DisplayChange,
    SystemResume,
    SessionUnlock,
    AppBarPositionChanged,
}

impl ShellRecoverySource {
    const fn diagnostic_name(self) -> &'static str {
        match self {
            Self::Startup => "startup",
            Self::TaskbarCreated => "taskbar_created",
            Self::Settings => "settings",
            Self::DisplayChange => "display_change",
            Self::SystemResume => "system_resume",
            Self::SessionUnlock => "session_unlock",
            Self::AppBarPositionChanged => "appbar_position_changed",
        }
    }
}

pub fn fullscreen_notification(
    is_thread_message: bool,
    message_id: u32,
    parameter: usize,
) -> Option<bool> {
    (is_thread_message && message_id == FULLSCREEN_NOTIFICATION_MESSAGE)
        .then_some(parameter != 0)
}

#[derive(Debug, Error)]
pub enum ShellIntegrationError {
    #[error(transparent)]
    Native(#[from] NativeError),
    #[error(transparent)]
    Taskbar(#[from] TaskbarStateError),
    #[error(transparent)]
    ExclusiveTaskbar(#[from] ExclusiveTaskbarError),
    #[error(transparent)]
    Geometry(#[from] lotus_dock::appbar::AppBarGeometryError),
    #[error("the Windows shell rejected AppBar message {0}")]
    AppBarRejected(&'static str),
    #[error("RegisterWindowMessageW could not allocate the Lotus AppBar callback")]
    CallbackRegistration,
}

impl From<windows::core::Error> for ShellIntegrationError {
    fn from(error: windows::core::Error) -> Self {
        Self::Native(error.into())
    }
}

impl ShellIntegrationError {
    fn recovery_stage(&self) -> &'static str {
        match self {
            Self::Taskbar(_) | Self::ExclusiveTaskbar(_) => "taskbar_ownership",
            Self::AppBarRejected("ABM_REMOVE") => "appbar_release",
            Self::Native(_)
            | Self::Geometry(_)
            | Self::AppBarRejected(_)
            | Self::CallbackRegistration => "appbar_setup",
        }
    }
}

pub struct ShellIntegration {
    taskbar_created_message: u32,
    recovery_enabled: bool,
    active: Option<ActiveShellIntegration>,
    pending_exclusive_start: Option<PendingExclusiveStart>,
    health: ShellIntegrationHealth,
}

impl ShellIntegration {
    pub fn new(settings: &DockSettings, dock: &DockWindow, enabled: bool) -> Self {
        let taskbar_created_message = register_taskbar_created_message();
        let mut integration = Self {
            taskbar_created_message,
            recovery_enabled: enabled,
            active: None,
            pending_exclusive_start: None,
            health: ShellIntegrationHealth::Disabled,
        };
        if enabled {
            if let Err(error) = TaskbarStateGuard::recover_abandoned() {
                crate::diagnostics::record_error(
                    "shell_integration.startup_recovery",
                    &error,
                );
            }
            integration.recover(settings, dock, ShellRecoverySource::Startup);
        }
        integration
    }

    pub const fn health(&self) -> ShellIntegrationHealth {
        self.health
    }

    pub fn has_reservations(&self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|active| active.appbar.is_some())
    }

    pub const fn requires_maintenance(&self) -> bool {
        self.active.is_some() || self.pending_exclusive_start.is_some()
    }

    /// Renews shell takeover only from a UI-owned heartbeat after the caller has established
    /// that the relevant presentation is usable. It performs no external waiting.
    pub fn report_ui_progress(&mut self, takeover_allowed: bool) {
        let takeover_allowed =
            takeover_allowed && self.health == ShellIntegrationHealth::Healthy;
        if let Some(active) = self.active.as_mut() {
            active.report_ui_progress(takeover_allowed);
        }
    }

    /// Performs the bounded liveness check that keeps a lost exclusive guardian fail-open.
    pub fn maintain(&mut self, settings: &DockSettings, dock: &DockWindow) -> bool {
        if let Some(pending) = self.pending_exclusive_start.as_ref()
            && let Some(result) = pending.start.try_complete()
        {
            let source = pending.source;
            self.pending_exclusive_start = None;
            match result {
                Ok(guard) => {
                    self.active =
                        Some(ActiveShellIntegration::start_exclusive(dock, guard));
                    self.finish_recovery(settings, dock, source);
                }
                Err(error) => {
                    self.record_recovery_failure(settings, dock, source, &error.into());
                }
            }
            return true;
        }
        let guardian_lost = self
            .active
            .as_mut()
            .is_some_and(ActiveShellIntegration::guardian_lost);
        if !guardian_lost {
            let previous_health = self.health;
            if let Some(active) = self.active.as_mut()
                && !active.is_healthy()
            {
                active.require_taskbar_refresh();
            }
            if self
                .active
                .as_ref()
                .is_some_and(ActiveShellIntegration::taskbar_refresh_expired)
            {
                crate::diagnostics::record_diagnostic(
                    "shell_integration.bridge_recovery_timed_out",
                    "native taskbar takeover was revoked after the fixed recovery deadline",
                );
                self.release_to_normal_placement(
                    settings,
                    dock,
                    "bridge_recovery_timed_out",
                );
                self.health = ShellIntegrationHealth::Degraded;
                return true;
            }
            if let Some(active) = self.active.as_mut()
                && active.taskbar_needs_refresh
            {
                match active
                    .taskbar
                    .as_mut()
                    .map_or(Ok(false), |taskbar| taskbar.refresh(dock))
                {
                    Ok(true) => {
                        active.accept_taskbar_health();
                        self.health = if self.taskbar_created_message != 0 {
                            ShellIntegrationHealth::Healthy
                        } else {
                            ShellIntegrationHealth::Degraded
                        };
                    }
                    Ok(false) => {}
                    Err(error) => {
                        crate::diagnostics::record_error(
                            "shell_integration.maintenance_reassert",
                            &error,
                        );
                    }
                }
            }
            return previous_health != self.health;
        }
        crate::diagnostics::record_state(
            "shell_integration.maintenance",
            &[("guardian_or_bridge_lost", 1)],
        );
        self.release_to_normal_placement(settings, dock, "maintenance_lost_ownership");
        self.health = ShellIntegrationHealth::Degraded;
        true
    }

    pub fn take_recovery_request(
        &self,
        is_thread_message: bool,
        message: u32,
    ) -> Option<ShellRecoverySource> {
        let private_wake =
            is_thread_message && message == crate::messages::SHELL_INTEGRATION_RECOVERY;
        let wake_failed = RECOVERY_WAKE_FAILED.swap(false, Ordering::AcqRel);
        if !private_wake && !wake_failed {
            return None;
        }
        if wake_failed {
            crate::diagnostics::record_diagnostic(
                "shell_integration.recovery_wake_failed",
                "the private thread wake failed; recovery resumed on the fallback window wake",
            );
        }

        if !RECOVERY_QUEUED.swap(false, Ordering::AcqRel) || !self.recovery_enabled {
            return None;
        }
        Some(match RECOVERY_SOURCE.swap(0, Ordering::AcqRel) {
            1 => ShellRecoverySource::AppBarPositionChanged,
            _ => ShellRecoverySource::TaskbarCreated,
        })
    }

    pub fn recover(
        &mut self,
        settings: &DockSettings,
        dock: &DockWindow,
        source: ShellRecoverySource,
    ) {
        if !self.recovery_enabled {
            self.release_to_normal_placement(settings, dock, "disabled");
            self.health = ShellIntegrationHealth::Disabled;
            return;
        }
        if self.taskbar_created_message == 0 {
            self.taskbar_created_message = register_taskbar_created_message();
        }
        crate::diagnostics::record_diagnostic(
            "shell_integration.recovery_requested",
            &format!("source={}", source.diagnostic_name()),
        );

        if !settings.replace_windows_taskbar {
            self.release_to_normal_placement(settings, dock, "disabled_by_settings");
            self.health = ShellIntegrationHealth::Disabled;
            crate::diagnostics::record_diagnostic(
                "shell_integration.recovery_succeeded",
                &format!("source={} health=disabled", source.diagnostic_name()),
            );
            return;
        }

        if self.active.is_none() {
            if settings.exclusive_taskbar_replacement {
                if self.pending_exclusive_start.is_none() {
                    match ExclusiveTaskbarGuard::start_async() {
                        Ok(start) => {
                            self.pending_exclusive_start =
                                Some(PendingExclusiveStart { start, source });
                            self.health = ShellIntegrationHealth::Starting;
                        }
                        Err(error) => {
                            self.record_recovery_failure(
                                settings,
                                dock,
                                source,
                                &error.into(),
                            );
                        }
                    }
                }
                return;
            }
            match ActiveShellIntegration::start_autohide() {
                Ok(active) => self.active = Some(active),
                Err(error) => {
                    self.record_recovery_failure(settings, dock, source, &error);
                    return;
                }
            }
        }
        self.finish_recovery(settings, dock, source);
    }

    fn finish_recovery(
        &mut self,
        settings: &DockSettings,
        dock: &DockWindow,
        source: ShellRecoverySource,
    ) {
        let outcome = self
            .active
            .as_mut()
            .expect("active shell integration was initialized above")
            .recover(settings, dock, source);
        match outcome {
            Ok(active_healthy) => {
                self.health = if self.taskbar_created_message != 0 && active_healthy {
                    ShellIntegrationHealth::Healthy
                } else {
                    ShellIntegrationHealth::Degraded
                };
                crate::diagnostics::record_diagnostic(
                    "shell_integration.recovery_succeeded",
                    &format!(
                        "source={} health={}",
                        source.diagnostic_name(),
                        health_name(self.health)
                    ),
                );
                if self.health == ShellIntegrationHealth::Degraded {
                    crate::diagnostics::record_diagnostic(
                        "shell_integration.recovery_degraded",
                        &format!("source={} health=degraded", source.diagnostic_name()),
                    );
                }
            }
            Err(error) => {
                self.record_recovery_failure(settings, dock, source, &error);
            }
        }
    }

    fn record_recovery_failure(
        &mut self,
        settings: &DockSettings,
        dock: &DockWindow,
        source: ShellRecoverySource,
        error: &ShellIntegrationError,
    ) {
        self.release_to_normal_placement(settings, dock, "recovery_failed");
        self.health = ShellIntegrationHealth::Degraded;
        crate::diagnostics::record_error("shell_integration.recovery_degraded", error);
        crate::diagnostics::record_diagnostic(
            "shell_integration.recovery_failed",
            &format!(
                "source={} stage={} fail_open=native_taskbar",
                source.diagnostic_name(),
                error.recovery_stage()
            ),
        );
    }

    fn release_to_normal_placement(
        &mut self,
        settings: &DockSettings,
        dock: &DockWindow,
        reason: &str,
    ) {
        self.pending_exclusive_start = None;
        if let Some(active) = self.active.as_mut() {
            active.revoke_takeover();
        }
        let guardian_lost = self
            .active
            .as_mut()
            .is_some_and(ActiveShellIntegration::guardian_lost);
        drop(self.active.take());
        if guardian_lost {
            crate::exclusive_taskbar::restore_verified_taskbars();
            if let Err(error) = TaskbarStateGuard::recover_abandoned() {
                crate::diagnostics::record_error(
                    "shell_integration.guardian_recovery",
                    &error,
                );
            }
        }
        dock.clear_appbar_ownership();
        if let Err(error) = dock.refresh_placement(settings) {
            crate::diagnostics::record_error(
                "shell_integration.fail_open_placement_failed",
                &error,
            );
            crate::diagnostics::record_diagnostic(
                "shell_integration.fail_open_placement_failed",
                &format!("reason={reason}"),
            );
        }
    }
}

struct PendingExclusiveStart {
    start: ExclusiveTaskbarStart,
    source: ShellRecoverySource,
}

fn register_taskbar_created_message() -> u32 {
    let registered = TASKBAR_CREATED_MESSAGE.load(Ordering::Acquire);
    if registered != 0 {
        return registered;
    }

    let registered = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    if registered != 0 {
        let _ = TASKBAR_CREATED_MESSAGE.compare_exchange(
            0,
            registered,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }
    TASKBAR_CREATED_MESSAGE.load(Ordering::Acquire)
}

pub(crate) fn queue_taskbar_created_recovery(hwnd: HWND, message: u32) -> bool {
    let taskbar_created = TASKBAR_CREATED_MESSAGE.load(Ordering::Acquire);
    if taskbar_created == 0 || message != taskbar_created {
        return false;
    }
    queue_recovery(hwnd, 0);
    true
}

fn queue_appbar_position_recovery(hwnd: HWND) {
    queue_recovery(hwnd, 1);
}

fn queue_recovery(hwnd: HWND, source: u32) {
    if RECOVERY_QUEUED.swap(true, Ordering::AcqRel) {
        if source == 0 {
            RECOVERY_SOURCE.store(0, Ordering::Release);
        }
        return;
    }
    RECOVERY_SOURCE.store(source, Ordering::Release);

    let thread_id = unsafe { GetCurrentThreadId() };
    if unsafe {
        PostThreadMessageW(
            thread_id,
            crate::messages::SHELL_INTEGRATION_RECOVERY,
            WPARAM(0),
            LPARAM(0),
        )
    }
    .is_err()
    {
        RECOVERY_WAKE_FAILED.store(true, Ordering::Release);
        let _ = unsafe { PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0)) };
    }
}

struct ActiveShellIntegration {
    appbar: Option<AppBars>,
    taskbar: Option<TaskbarOwnership>,
    taskbar_needs_refresh: bool,
    taskbar_refresh_started: Option<std::time::Instant>,
}

impl ActiveShellIntegration {
    fn start_autohide() -> Result<Self, ShellIntegrationError> {
        let mut taskbar = TaskbarOwnership::Autohide {
            guard: TaskbarStateGuard::enable_autohide()?,
        };
        let taskbar_needs_refresh = !taskbar.is_healthy();
        Ok(Self {
            appbar: None,
            taskbar: Some(taskbar),
            taskbar_needs_refresh,
            taskbar_refresh_started: taskbar_needs_refresh.then(std::time::Instant::now),
        })
    }

    fn start_exclusive(dock: &DockWindow, guard: ExclusiveTaskbarGuard) -> Self {
        let bridge = ExplorerBridgeLease::attach(dock.hwnd());
        if bridge.is_none() {
            crate::diagnostics::record_diagnostic(
                "shell_integration.bridge_attachment_failed",
                "mode=exclusive",
            );
        }
        let mut taskbar = TaskbarOwnership::Exclusive {
            bridge,
            guard: Box::new(guard),
        };
        let taskbar_needs_refresh = !taskbar.is_healthy();
        Self {
            appbar: None,
            taskbar: Some(taskbar),
            taskbar_needs_refresh,
            taskbar_refresh_started: taskbar_needs_refresh.then(std::time::Instant::now),
        }
    }

    fn is_healthy(&mut self) -> bool {
        self.taskbar
            .as_mut()
            .is_some_and(TaskbarOwnership::is_healthy)
    }

    fn guardian_lost(&mut self) -> bool {
        self.taskbar
            .as_mut()
            .is_some_and(TaskbarOwnership::guardian_lost)
    }

    fn require_taskbar_refresh(&mut self) {
        self.taskbar_needs_refresh = true;
        self.taskbar_refresh_started
            .get_or_insert_with(std::time::Instant::now);
    }

    fn accept_taskbar_health(&mut self) {
        self.taskbar_needs_refresh = false;
        self.taskbar_refresh_started = None;
    }

    fn taskbar_refresh_expired(&self) -> bool {
        self.taskbar_needs_refresh
            && self
                .taskbar_refresh_started
                .is_some_and(|started| started.elapsed() >= TASKBAR_REFRESH_TIMEOUT)
    }

    fn report_ui_progress(&mut self, takeover_allowed: bool) {
        if let Some(taskbar) = self.taskbar.as_ref() {
            taskbar.report_ui_progress(takeover_allowed);
        }
    }

    fn revoke_takeover(&self) {
        if let Some(taskbar) = self.taskbar.as_ref() {
            taskbar.revoke_takeover();
        }
    }

    fn recover(
        &mut self,
        settings: &DockSettings,
        dock: &DockWindow,
        source: ShellRecoverySource,
    ) -> Result<bool, ShellIntegrationError> {
        if source == ShellRecoverySource::AppBarPositionChanged
            && !settings.auto_hide_dock
            && let Some(appbar) = self.appbar.as_ref()
        {
            appbar.refresh_position(dock, settings)?;
            // Geometry notifications do not imply an Explorer restart. Avoid
            // reconfiguring the bridge or asking the guardian to re-hide windows.
            let healthy = self.is_healthy();
            if !healthy {
                self.require_taskbar_refresh();
            }
            return Ok(healthy);
        }
        if source == ShellRecoverySource::TaskbarCreated {
            // Auto-hidden docks have no AppBar, but still need new Explorer hooks.
            self.require_taskbar_refresh();
        }
        if !settings.auto_hide_dock
            && source != ShellRecoverySource::TaskbarCreated
            && let Some(bars) = self.appbar.as_ref()
            && bars.matches_displays(settings)?
        {
            bars.refresh_position(dock, settings)?;
            self.require_taskbar_refresh();
        } else if let Some(appbar) = self.appbar.as_mut() {
            appbar.release_for_recovery(source)?;
            drop(self.appbar.take());
            dock.clear_appbar_ownership();
            self.require_taskbar_refresh();
        }
        let ownership_healthy = if self.taskbar_needs_refresh {
            let healthy = self
                .taskbar
                .as_mut()
                .map_or(Ok(false), |taskbar| taskbar.refresh(dock))?;
            if healthy {
                self.accept_taskbar_health();
            } else {
                self.require_taskbar_refresh();
            }
            healthy
        } else {
            self.is_healthy()
        };
        if settings.auto_hide_dock {
            dock.clear_appbar_ownership();
            dock.refresh_placement(settings)?;
        } else if self.appbar.is_none() {
            self.appbar = Some(AppBars::register(dock, settings)?);
        }
        Ok(ownership_healthy)
    }
}

enum TaskbarOwnership {
    Autohide {
        guard: TaskbarStateGuard,
    },
    Exclusive {
        bridge: Option<ExplorerBridgeLease>,
        guard: Box<ExclusiveTaskbarGuard>,
    },
}

impl TaskbarOwnership {
    fn report_ui_progress(&self, takeover_allowed: bool) {
        if let Self::Exclusive { bridge, guard } = self {
            if let Some(bridge) = bridge.as_ref() {
                bridge.report_ui_progress(takeover_allowed);
            }
            if takeover_allowed {
                guard.report_ui_progress();
            }
        }
    }

    fn revoke_takeover(&self) {
        if let Self::Exclusive { bridge, guard } = self {
            if let Some(bridge) = bridge.as_ref() {
                bridge.revoke_takeover();
            }
            guard.revoke_takeover();
        }
    }

    fn is_healthy(&mut self) -> bool {
        match self {
            Self::Autohide { guard } => match guard.ensure_autohide() {
                Ok(_) => true,
                Err(error) => {
                    crate::diagnostics::record_error(
                        "shell_integration.autohide_unavailable",
                        &error,
                    );
                    false
                }
            },
            Self::Exclusive { bridge, guard } => {
                bridge.as_ref().is_some_and(ExplorerBridgeLease::is_usable)
                    && guard.is_alive().unwrap_or(false)
            }
        }
    }

    fn guardian_lost(&mut self) -> bool {
        match self {
            Self::Autohide { .. } => false,
            Self::Exclusive { guard, .. } => !guard.is_alive().unwrap_or(false),
        }
    }

    fn refresh(&mut self, dock: &DockWindow) -> Result<bool, ShellIntegrationError> {
        match self {
            Self::Autohide { guard } => {
                guard.ensure_autohide()?;
                Ok(true)
            }
            Self::Exclusive { bridge, guard } => {
                let configured = if bridge
                    .as_ref()
                    .is_none_or(ExplorerBridgeLease::should_replace)
                {
                    drop(bridge.take());
                    *bridge = ExplorerBridgeLease::attach(dock.hwnd());
                    bridge.as_ref().is_some_and(ExplorerBridgeLease::is_usable)
                } else {
                    bridge
                        .as_ref()
                        .is_some_and(|bridge| bridge.reassert() && bridge.is_usable())
                };
                guard.reassert_hidden()?;
                if bridge.is_none() {
                    crate::diagnostics::record_diagnostic(
                        "shell_integration.bridge_attachment_failed",
                        "mode=exclusive",
                    );
                }
                Ok(configured && guard.is_alive()?)
            }
        }
    }
}

const fn health_name(health: ShellIntegrationHealth) -> &'static str {
    match health {
        ShellIntegrationHealth::Disabled => "disabled",
        ShellIntegrationHealth::Starting => "starting",
        ShellIntegrationHealth::Healthy => "healthy",
        ShellIntegrationHealth::Degraded => "degraded",
    }
}
