//! Confirm the original installed image against its local SHA-256 catalog.
//! No UI, downloads or trust prompts during sign-in.
use std::fs::File;
use std::os::windows::io::AsRawHandle;
use std::path::Path;

use windows::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::Security::Cryptography::Catalog::{
    CATALOG_INFO, CryptCATAdminAcquireContext2, CryptCATAdminCalcHashFromFileHandle2,
    CryptCATAdminEnumCatalogFromHash, CryptCATAdminReleaseCatalogContext,
    CryptCATAdminReleaseContext, CryptCATCatalogInfoFromContext,
};
use windows::Win32::Security::WinTrust::{
    DRIVER_ACTION_VERIFY, WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_CATALOG_INFO,
    WINTRUST_DATA, WINTRUST_DATA_0, WTD_CACHE_ONLY_URL_RETRIEVAL, WTD_CHOICE_CATALOG,
    WTD_UI_NONE, WinVerifyTrust,
};
use windows::core::{HSTRING, PCWSTR, w};

struct Catalog {
    admin: isize,
    entry: isize,
}

impl Drop for Catalog {
    fn drop(&mut self) {
        // SAFETY: Release the optional enumeration result before its context.
        unsafe {
            if self.entry != 0 {
                let _ = CryptCATAdminReleaseCatalogContext(self.admin, self.entry, 0);
            }
            let _ = CryptCATAdminReleaseContext(self.admin, 0);
        }
    }
}

pub(super) fn trusted(path: &Path, input: &File) -> bool {
    let mut admin = 0;
    let file = HANDLE(input.as_raw_handle());
    let mut hash = [0u8; 32];
    let mut size = 32;
    // SAFETY: The file remains open throughout the synchronous verification.
    // The hash buffer has exactly the requested SHA-256 length.
    unsafe {
        if CryptCATAdminAcquireContext2(
            &raw mut admin,
            Some(&DRIVER_ACTION_VERIFY),
            w!("SHA256"),
            None,
            None,
        )
        .is_err()
        {
            return false;
        }
        let mut catalog = Catalog { admin, entry: 0 };
        if CryptCATAdminCalcHashFromFileHandle2(
            admin,
            file,
            &raw mut size,
            Some(hash.as_mut_ptr()),
            None,
        )
        .is_err()
            || size != 32
        {
            return false;
        }
        catalog.entry = CryptCATAdminEnumCatalogFromHash(admin, &hash, None, None);
        let mut info = CATALOG_INFO {
            cbStruct: u32::try_from(size_of::<CATALOG_INFO>())
                .expect("fixed Win32 structure"),
            ..Default::default()
        };
        if catalog.entry == 0
            || CryptCATCatalogInfoFromContext(catalog.entry, &raw mut info, 0).is_err()
        {
            return false;
        }
        let name = HSTRING::from(path.as_os_str());
        let tag = HSTRING::from(hash.map(|byte| format!("{byte:02X}")).concat());
        let mut member = WINTRUST_CATALOG_INFO {
            cbStruct: u32::try_from(size_of::<WINTRUST_CATALOG_INFO>())
                .expect("fixed Win32 structure"),
            pcwszCatalogFilePath: PCWSTR(info.wszCatalogFile.as_ptr()),
            pcwszMemberTag: PCWSTR(tag.as_ptr()),
            pcwszMemberFilePath: PCWSTR(name.as_ptr()),
            hMemberFile: file,
            pbCalculatedFileHash: hash.as_mut_ptr(),
            cbCalculatedFileHash: size,
            hCatAdmin: admin,
            ..Default::default()
        };
        let mut data = WINTRUST_DATA {
            cbStruct: u32::try_from(size_of::<WINTRUST_DATA>())
                .expect("fixed Win32 structure"),
            dwUIChoice: WTD_UI_NONE,
            dwUnionChoice: WTD_CHOICE_CATALOG,
            Anonymous: WINTRUST_DATA_0 {
                pCatalog: &raw mut member,
            },
            dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL,
            ..Default::default()
        };
        let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
        WinVerifyTrust(
            windows::Win32::Foundation::HWND(INVALID_HANDLE_VALUE.0),
            &raw mut action,
            (&raw mut data).cast(),
        ) == 0
    }
}
