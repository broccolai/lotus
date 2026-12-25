//! Optional Windows Search provider. Only the Search workers call these APIs.
use std::fs;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_ATTRIBUTE_SYSTEM, GetDriveTypeW,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, DISPATCH_FLAGS, DISPATCH_METHOD,
    DISPATCH_PROPERTYGET, DISPPARAMS, IDispatch,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::System::WindowsProgramming::DRIVE_FIXED;
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music,
    FOLDERID_Pictures, FOLDERID_Profile, FOLDERID_Videos, KF_FLAG_DONT_VERIFY,
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, SHGetKnownFolderPath,
    ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{BSTR, GUID, HSTRING, PCWSTR, Result, w};

use crate::com::{SingleThreadedApartment, take_task_string};

const MAX_CANDIDATES: usize = 32;
const MAX_FILES: usize = 8;
const EXTENSIONS: &[&str] = &[
    "txt", "md", "pdf", "docx", "xlsx", "pptx", "png", "jpg", "jpeg", "gif", "webp", "bmp",
    "mp3", "wav", "flac", "m4a", "mp4", "mkv", "mov",
];

pub fn find(query: &str, current: impl Fn() -> bool) -> Vec<PathBuf> {
    let Ok(_apartment) = SingleThreadedApartment::enter() else {
        return Vec::new();
    };
    let roots = local_roots();
    if roots.is_empty() || !current() {
        return Vec::new();
    }
    let sql = statement(query, &roots);
    read_index(&sql, &roots, &current).unwrap_or_default()
}

fn statement(query: &str, roots: &[PathBuf]) -> String {
    let scopes = roots
        .iter()
        .map(|root| {
            let path = root.to_string_lossy().replace('\'', "''");
            format!("SCOPE='file:{path}'")
        })
        .collect::<Vec<_>>()
        .join(" OR ");
    let mut literal = String::new();
    for ch in query.chars() {
        match ch {
            '\'' => literal.push_str("''"),
            '%' | '_' | '[' | ']' => {
                literal.push('[');
                literal.push(ch);
                literal.push(']');
            }
            _ => literal.push(ch),
        }
    }
    format!(
        "SELECT TOP {MAX_CANDIDATES} System.ItemPathDisplay FROM SystemIndex \
        WHERE ({scopes}) AND System.FileName LIKE '%{literal}%' \
        ORDER BY System.DateModified DESC"
    )
}

// ADODB.Recordset automation keeps Search.CollatorDSO in-process without
// invoking a command interpreter or placing the query on a command line.
fn read_index(
    sql: &str,
    roots: &[PathBuf],
    current: &impl Fn() -> bool,
) -> Result<Vec<PathBuf>> {
    const RECORDSET: GUID = GUID::from_u128(0x00000535_0000_0010_8000_00aa006d2ea4);
    let rows: IDispatch =
        unsafe { CoCreateInstance(&RECORDSET, None, CLSCTX_INPROC_SERVER) }?;
    // IDispatch arguments are reversed: adCmdText, adLockReadOnly, adOpenForwardOnly,
    // connection string, command text.
    invoke(
        &rows,
        w!("Open"),
        DISPATCH_METHOD,
        &mut [
            1_i32.into(),
            1_i32.into(),
            0_i32.into(),
            "Provider=Search.CollatorDSO;Extended Properties='Application=Windows';".into(),
            sql.into(),
        ],
    )?;
    let fields = IDispatch::try_from(&get(&rows, w!("Fields"))?)?;
    let field = IDispatch::try_from(&invoke(
        &fields,
        w!("Item"),
        DISPATCH_PROPERTYGET,
        &mut [0_i32.into()],
    )?)?;
    let mut files = Vec::new();
    for _ in 0..MAX_CANDIDATES {
        if !current() || bool::try_from(&get(&rows, w!("EOF"))?)? {
            break;
        }
        if let Ok(value) = BSTR::try_from(&get(&field, w!("Value"))?)
            && let Ok(text) = String::from_utf16(&value)
            && let Some(path) = document(&text, roots)
            && !files.contains(&path)
            && accessible(&path, false)
        {
            files.push(path);
            if files.len() == MAX_FILES {
                break;
            }
        }
        invoke(&rows, w!("MoveNext"), DISPATCH_METHOD, &mut [])?;
    }
    Ok(files)
}

fn get(object: &IDispatch, name: PCWSTR) -> Result<VARIANT> {
    invoke(object, name, DISPATCH_PROPERTYGET, &mut [])
}

fn invoke(
    object: &IDispatch,
    name: PCWSTR,
    flags: DISPATCH_FLAGS,
    args: &mut [VARIANT],
) -> Result<VARIANT> {
    let mut id = 0;
    let mut result = VARIANT::default();
    let params = DISPPARAMS {
        rgvarg: args.as_mut_ptr(),
        cArgs: u32::try_from(args.len()).expect("fixed ADO argument count"),
        ..DISPPARAMS::default()
    };
    // All names are static wide strings. The argument array and output variant
    // remain owned by this apartment throughout the synchronous call.
    unsafe {
        object.GetIDsOfNames(&GUID::zeroed(), &raw const name, 1, 0, &raw mut id)?;
        object.Invoke(
            id,
            &GUID::zeroed(),
            0,
            flags,
            &raw const params,
            Some(&raw mut result),
            None,
            None,
        )?;
    }
    Ok(result)
}

fn known_path(id: &GUID) -> Option<PathBuf> {
    // Do not probe redirected shares while resolving the user's folders.
    let raw = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY, None) }.ok()?;
    let text = unsafe { take_task_string(raw) }.ok()?;
    local_name(&text).then(|| PathBuf::from(text))
}

fn local_roots() -> Vec<PathBuf> {
    let Some(profile) = known_path(&FOLDERID_Profile) else {
        return Vec::new();
    };
    let Some(drive) = profile.ancestors().last() else {
        return Vec::new();
    };
    if unsafe { GetDriveTypeW(&HSTRING::from(drive.as_os_str())) } != DRIVE_FIXED {
        return Vec::new();
    }
    [
        FOLDERID_Desktop,
        FOLDERID_Documents,
        FOLDERID_Downloads,
        FOLDERID_Music,
        FOLDERID_Pictures,
        FOLDERID_Videos,
    ]
    .iter()
    .filter_map(known_path)
    .filter(|root| root != &profile && root.starts_with(&profile) && accessible(root, true))
    .collect()
}

fn local_name(text: &str) -> bool {
    let [drive, b':', b'\\', ..] = text.as_bytes() else {
        return false;
    };
    drive.is_ascii_alphabetic()
        && !text[3..].contains([':', '/', '"', '<', '>', '|', '?', '*'])
        && !text[3..]
            .split('\\')
            .any(|part| part.is_empty() || part.ends_with(['.', ' ']))
        && !text.chars().any(|c| {
            c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
}

fn document(text: &str, roots: &[PathBuf]) -> Option<PathBuf> {
    let path = Path::new(text);
    if !local_name(text) || !roots.iter().any(|root| path.starts_with(root)) {
        return None;
    }
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    EXTENSIONS
        .contains(&extension.as_str())
        .then(|| path.to_owned())
}

fn accessible(path: &Path, directory: bool) -> bool {
    // Inspect parents first. Never follow a junction into a share or hydrate
    // a cloud placeholder. Only probe paths returned by the index/known folders.
    let mut prefix = PathBuf::new();
    for component in path.components() {
        prefix.push(component);
        if !matches!(component, std::path::Component::Normal(_)) {
            continue;
        }
        let Ok(metadata) = fs::symlink_metadata(&prefix) else {
            return false;
        };
        if metadata.file_attributes()
            & (FILE_ATTRIBUTE_HIDDEN
                | FILE_ATTRIBUTE_SYSTEM
                | FILE_ATTRIBUTE_OFFLINE
                | FILE_ATTRIBUTE_REPARSE_POINT)
                .0
            != 0
        {
            return false;
        }
        if prefix == path {
            return if directory {
                metadata.is_dir()
            } else {
                metadata.is_file()
            };
        }
    }
    false
}

pub fn open(path: &Path) {
    let Ok(_apartment) = SingleThreadedApartment::enter() else {
        return;
    };
    let Some(text) = path.to_str() else {
        return;
    };
    if document(text, &local_roots()).is_none() || !accessible(path, false) {
        return;
    }
    // No launch-target parsing, environment expansion, parameters or usage record.
    let file = HSTRING::from(text);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: u32::try_from(size_of::<SHELLEXECUTEINFOW>())
            .expect("shell structure fits u32"),
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("open"),
        lpFile: PCWSTR(file.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..SHELLEXECUTEINFOW::default()
    };
    let _ = unsafe { ShellExecuteExW(&raw mut info) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_filename_and_local_document_boundary() {
        let roots = [PathBuf::from(r"C:\Users\O'Neil\Documents")];
        let sql = statement("50%_['x']", &roots);
        assert!(sql.contains(r"SCOPE='file:C:\Users\O''Neil\Documents'"));
        assert!(sql.contains("LIKE '%50[%][_][[]''x''[]]%'"));
        assert!(document(r"C:\Users\O'Neil\Documents\Budget.PDF", &roots).is_some());
        for name in [
            r"\\host\share\Budget.pdf",
            r"\\?\C:\Users\O'Neil\Documents\Budget.pdf",
            r"C:\Users\O'Neil\Documents2\Budget.pdf",
            r"C:\Users\O'Neil\Documents\..\Budget.pdf",
            r"C:\Users\O'Neil\Documents\Budget.pdf:stream.txt",
            r"C:\Users\O'Neil\Documents\Budget.pdf.exe",
            r"C:\Users\O'Neil\Documents\Budget.lnk",
            r"C:\Users\O'Neil\Documents\Budget.cmd",
        ] {
            assert!(document(name, &roots).is_none());
        }
    }
}
