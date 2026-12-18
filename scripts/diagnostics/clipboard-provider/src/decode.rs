//! No generic event formatter. Only fixed labels and scalar results leave this module.
use std::mem::offset_of;
use std::ptr::null;
use std::slice;

use windows_sys::Win32::System::Diagnostics::Etw::*;
use windows_sys::core::GUID;

pub const SKETCH: GUID = GUID::from_u128(0x4f30aa6d_f172_558c_7377_2eba41a4ed57);
pub const WINRT: GUID = GUID::from_u128(0x28d62fb0_2131_41d6_84e8_e2325867964c);
pub const OLE: GUID = GUID::from_u128(0x3e0e3a92_b00b_4456_9dee_f40aba77f00e);
const RENDER: &str = "ImageGeneratePasteData";
const COPY: &str = "CopiedToClipboard";
const STATICS: &str = "CClipboardStatics_MethodDiagnostics";
const METHODS: &str = "OLE_Clipboard_MethodDiagnostics";
pub const SOURCES: [(GUID, &[&str]); 3] = [
    (SKETCH, &[RENDER, COPY]),
    (WINRT, &[STATICS]),
    (OLE, &[METHODS]),
];

fn same(a: GUID, b: GUID) -> bool {
    (a.data1, a.data2, a.data3, a.data4) == (b.data1, b.data2, b.data3, b.data4)
}

#[derive(Debug, PartialEq)]
pub enum Hit {
    Copied,
    Start(&'static str),
    Stop(bool),
    Method(&'static str, u32),
}

impl std::fmt::Display for Hit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Copied => write!(f, "{COPY}"),
            Self::Start(format) => write!(f, "{RENDER} start Format={format}"),
            Self::Stop(ok) => write!(f, "{RENDER} stop Succeeded={ok}"),
            Self::Method(api, hr) => write!(f, "{api} hr=0x{hr:08X}"),
        }
    }
}

struct Schema<'a> {
    event: &'a EVENT_RECORD,
    data: &'a [u8],
    info: &'a TRACE_EVENT_INFO,
}

impl Schema<'_> {
    fn matches(&self, offset: u32, expected: &str) -> bool {
        let start = offset as usize;
        let end = start + 2 * (expected.len() + 1);
        offset != 0
            && self.data.get(start..end).is_some_and(|s| {
                s.iter().copied().eq(expected
                    .encode_utf16()
                    .chain([0])
                    .flat_map(u16::to_le_bytes))
            })
    }

    // Ask TDH only for the named scalar. Never walk, format or serialize the payload.
    fn field(&self, name: &str) -> Option<Field> {
        let count = self.info.TopLevelPropertyCount as usize;
        let offset = offset_of!(TRACE_EVENT_INFO, EventPropertyInfoArray);
        if count > (self.data.len() - offset) / size_of::<EVENT_PROPERTY_INFO>() {
            return None;
        }
        // SAFETY: the TDH buffer is aligned, and the array bounds were checked above.
        let properties = unsafe {
            slice::from_raw_parts(
                self.data.as_ptr().add(offset).cast::<EVENT_PROPERTY_INFO>(),
                count,
            )
        };
        let property = properties
            .iter()
            .find(|p| self.matches(p.NameOffset, name))?;
        if property.Flags
            & (PropertyStruct
                | PropertyParamCount
                | PropertyParamFixedCount
                | PropertyHasCustomSchema)
            != 0
        {
            return None;
        }
        let wide: Vec<_> = name.encode_utf16().chain([0]).collect();
        let desc = PROPERTY_DATA_DESCRIPTOR {
            PropertyName: wide.as_ptr() as u64,
            ArrayIndex: u32::MAX,
            Reserved: 0,
        };
        // SAFETY: a scalar uses nonStructType. All inputs live for both synchronous calls.
        unsafe {
            let mut field = Field {
                kind: property.Anonymous1.nonStructType.InType.into(),
                bytes: [0; 96],
                size: 0,
            };
            if TdhGetPropertySize(self.event, 0, null(), 1, &desc, &mut field.size) != 0
                || field.size as usize > field.bytes.len()
                || TdhGetProperty(
                    self.event,
                    0,
                    null(),
                    1,
                    &desc,
                    field.size,
                    field.bytes.as_mut_ptr(),
                ) != 0
            {
                return None;
            }
            Some(field)
        }
    }

    fn method(
        &self,
        api: &str,
        result: &str,
        allowed: &[&'static str],
    ) -> Result<Option<Hit>, ()> {
        let value = self.field(api).ok_or(())?;
        let Some(name) = allowed.iter().find(|name| value.text_is(name)) else {
            return Ok(None);
        };
        let hr = self.field(result).ok_or(())?;
        match hr.kind {
            TDH_INTYPE_INT32 | TDH_INTYPE_UINT32 | TDH_INTYPE_HEXINT32 if hr.size == 4 => {
                Ok(Some(Hit::Method(
                    name,
                    u32::from_le_bytes(hr.bytes[..4].try_into().unwrap()),
                )))
            }
            _ => Err(()),
        }
    }
}

struct Field {
    kind: i32,
    bytes: [u8; 96],
    size: u32,
}

impl Field {
    fn text_is(&self, expected: &str) -> bool {
        let bytes = &self.bytes[..self.size as usize];
        let wide = expected.encode_utf16().flat_map(u16::to_le_bytes);
        match self.kind {
            TDH_INTYPE_UNICODESTRING => bytes.iter().copied().eq(wide.chain([0, 0])),
            TDH_INTYPE_MANIFEST_COUNTEDSTRING | TDH_INTYPE_COUNTEDSTRING => {
                bytes.iter().copied().eq(((expected.len() * 2) as u16)
                    .to_le_bytes()
                    .into_iter()
                    .chain(wide))
            }
            TDH_INTYPE_ANSISTRING => bytes.strip_suffix(&[0]) == Some(expected.as_bytes()),
            _ => false,
        }
    }
}

// None means outside the allowlist. Err means an expected schema or value was unavailable.
// SAFETY: event and its backing metadata/payload must be valid for the duration of this call.
pub unsafe fn decode(event: &EVENT_RECORD, pid: u32) -> Result<Option<Hit>, ()> {
    let header = &event.EventHeader;
    let provider = header.ProviderId;
    if header.ProcessId != pid || !SOURCES.iter().any(|(id, _)| same(*id, provider)) {
        return Ok(None);
    }
    let mut storage = [0u64; 2048];
    let mut size = size_of_val(&storage) as u32;
    let ptr = storage.as_mut_ptr().cast::<TRACE_EVENT_INFO>();
    // SAFETY: storage is aligned for TRACE_EVENT_INFO and TDH receives its byte capacity.
    let schema = unsafe {
        let code = TdhGetEventInformation(event, 0, null(), ptr, &mut size);

        if code != 0
            || (size as usize) < size_of::<TRACE_EVENT_INFO>()
            || size as usize > size_of_val(&storage)
        {
            return Err(());
        }
        Schema {
            event,
            data: slice::from_raw_parts(ptr.cast(), size as usize),
            info: &*ptr,
        }
    };
    if schema.info.DecodingSource != DecodingSourceTlg {
        return Ok(None);
    }
    // SAFETY: the TraceLogging source uses EventNameOffset in this union.
    let name = unsafe { schema.info.Anonymous1.EventNameOffset };
    if same(provider, WINRT) && schema.matches(name, STATICS) {
        return schema.method("apiName", "hr", &["SetContent", "Flush"]);
    }
    if same(provider, OLE) && schema.matches(name, METHODS) {
        return schema.method(
            "ApiName",
            "HRESULT",
            &["OleSetClipboard", "OleFlushClipboard"],
        );
    }
    if !same(provider, SKETCH) {
        return Ok(None);
    }
    if schema.matches(name, COPY) {
        return Ok(Some(Hit::Copied));
    }
    if !schema.matches(name, RENDER) {
        return Ok(None);
    }
    match u32::from(header.EventDescriptor.Opcode) {
        EVENT_TRACE_TYPE_START => {
            let format = schema.field("Format").ok_or(())?;
            let label = ["Bitmap", "PNG"]
                .into_iter()
                .find(|s| format.text_is(s))
                .ok_or(())?;
            Ok(Some(Hit::Start(label)))
        }
        EVENT_TRACE_TYPE_END => {
            let success = schema.field("Succeeded").ok_or(())?;
            match (success.kind, &success.bytes[..success.size as usize]) {
                (TDH_INTYPE_BOOLEAN, [v @ 0..=1, 0, 0, 0])
                | (TDH_INTYPE_UINT8 | TDH_INTYPE_INT8, [v @ 0..=1]) => {
                    Ok(Some(Hit::Stop(*v == 1)))
                }
                _ => Err(()),
            }
        }
        _ => Err(()),
    }
}
