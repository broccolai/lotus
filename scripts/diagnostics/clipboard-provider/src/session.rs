use std::mem::offset_of;
use std::ptr::null;

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::Diagnostics::Etw::*;
use windows_sys::core::GUID;

use crate::check;
use crate::decode::SOURCES;

pub const NAME: &str = "Lotus.SnippingTool.CopyDiagnostic";

#[repr(C)]
struct Properties {
    props: EVENT_TRACE_PROPERTIES,
    logger: [u16; 1024],
}

impl Properties {
    fn new() -> Self {
        let mut props = EVENT_TRACE_PROPERTIES::default();
        props.Wnode.BufferSize = size_of::<Self>() as u32;
        props.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        props.Wnode.ClientContext = 1; // QPC, converted to FILETIME by ProcessTrace
        props.LoggerNameOffset = offset_of!(Self, logger) as u32;
        props.LogFileMode = EVENT_TRACE_REAL_TIME_MODE
            | EVENT_TRACE_NO_PER_PROCESSOR_BUFFERING
            | EVENT_TRACE_INDEPENDENT_SESSION_MODE
            | EVENT_TRACE_STOP_ON_HYBRID_SHUTDOWN;
        props.BufferSize = 32;
        props.MinimumBuffers = 4;
        props.MaximumBuffers = 8;
        props.FlushTimer = 1;
        Self {
            props,
            logger: [0; 1024],
        }
    }
}

// Keep the variable-length UTF-8 names at the SDK-defined offset, before any tail padding.
#[repr(C)]
struct NameFilter {
    any: u64,
    all: u64,
    level: u8,
    include: u8,
    count: u16,
    names: [u8; 128],
}

impl NameFilter {
    fn build(names: &[&str]) -> (Self, u32) {
        let mut filter = Self {
            any: 0,
            all: 0,
            level: TRACE_LEVEL_VERBOSE as u8,
            include: 1,
            count: names.len() as u16,
            names: [0; 128],
        };
        let offset = offset_of!(EVENT_FILTER_EVENT_NAME, Names);
        const {
            assert!(offset_of!(Self, names) == offset_of!(EVENT_FILTER_EVENT_NAME, Names));
        }
        let bytes = &mut filter.names;
        let mut used = 0;
        for name in names {
            bytes[used..used + name.len()].copy_from_slice(name.as_bytes());
            used += name.len();
            bytes[used] = 0;
            used += 1;
        }
        (filter, (offset + used) as u32)
    }
}

pub struct Session(Option<CONTROLTRACE_HANDLE>);

impl Session {
    pub fn start(name: &[u16]) -> Result<Self, String> {
        let mut handle = CONTROLTRACE_HANDLE::default();
        let mut props = Properties::new();
        // SAFETY: NUL-terminated name, zero file offset and writable logger storage.
        check("StartTraceW", unsafe {
            StartTraceW(&mut handle, name.as_ptr(), (&raw mut props).cast())
        })?;
        Ok(Self(Some(handle)))
    }

    pub fn enable(&self, pid: u32) -> Result<(), String> {
        for (id, names) in SOURCES {
            self.enable_filtered(pid, id, names)?;
        }
        Ok(())
    }

    fn enable_filtered(&self, pid: u32, id: GUID, names: &[&str]) -> Result<(), String> {
        let (filter, size) = NameFilter::build(names);
        let mut descriptors = [
            EVENT_FILTER_DESCRIPTOR {
                Ptr: (&raw const pid) as u64,
                Size: size_of::<u32>() as u32,
                Type: EVENT_FILTER_TYPE_PID,
            },
            EVENT_FILTER_DESCRIPTOR {
                Ptr: (&raw const filter) as u64,
                Size: size,
                Type: EVENT_FILTER_TYPE_EVENT_NAME,
            },
        ];
        let params = ENABLE_TRACE_PARAMETERS {
            Version: ENABLE_TRACE_PARAMETERS_VERSION_2,
            EnableFilterDesc: descriptors.as_mut_ptr(),
            FilterDescCount: descriptors.len() as u32,
            ..Default::default()
        };
        // SAFETY: both filters are live throughout this bounded, synchronous enable.
        // Never fall back to an unfiltered enable if either filter is rejected.
        check(names[0], unsafe {
            EnableTraceEx2(
                self.0.unwrap(),
                &id,
                EVENT_CONTROL_CODE_ENABLE_PROVIDER,
                TRACE_LEVEL_VERBOSE as u8,
                u64::MAX,
                0,
                1000,
                &params,
            )
        })
    }

    pub fn stop(&mut self) -> Result<(u32, u32), String> {
        let Some(handle) = self.0 else {
            return Ok((0, 0));
        };
        let mut props = Properties::new();
        // SAFETY: stop only our successfully created handle, never another session by name.
        let code = unsafe {
            ControlTraceW(
                handle,
                null(),
                (&raw mut props).cast(),
                EVENT_TRACE_CONTROL_STOP,
            )
        };
        if matches!(
            code,
            ERROR_SUCCESS | ERROR_MORE_DATA | ERROR_WMI_INSTANCE_NOT_FOUND
        ) {
            self.0 = None;
        }
        check("ControlTraceW(STOP)", code)?;
        Ok((props.props.EventsLost, props.props.RealTimeBuffersLost))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if self.stop().is_err() && self.0.is_some() {
            let _ = self.stop();
        }
    }
}
