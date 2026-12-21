//! Only use private shell interfaces with the inspected System32 registrations.
mod catalog;
pub(super) mod desktop;
mod revision;

use std::fs::File;
use std::io::{Read, Seek};
use std::path::Path;

use sha2::{Digest, Sha256};
use windows::core::GUID;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub(super) fn registered(class: &GUID, file: &str, path: &Path) -> Result<bool> {
    let key = windows_registry::CLASSES_ROOT
        .open(format!(r"CLSID\{{{class:?}}}\InprocServer32"))?;
    let location = key.get_string("")?;
    let relative = format!(r"%SystemRoot%\System32\{file}");
    Ok(location.eq_ignore_ascii_case(&relative)
        || location.eq_ignore_ascii_case(&path.to_string_lossy()))
}

pub(super) enum Mismatch {
    Changed([u8; 32]),
    Catalog { actual: [u8; 32], error: String },
}

pub(super) fn mismatch(
    path: &Path,
    file: &str,
    expected: [u8; 32],
) -> std::io::Result<Option<Mismatch>> {
    let mut input = File::open(path)?;
    let actual = image_digest(&mut input)?;
    if actual == expected {
        return Ok(None);
    }
    if let Some(layout) = revision::Layout::for_file(file)
        && input.metadata()?.len() == layout.size as u64
    {
        input.rewind()?;
        let mut bytes = vec![0; layout.size];
        input.read_exact(&mut bytes)?;
        if layout.matches(&mut bytes, expected) {
            input.rewind()?;
            return Ok(catalog::verify(path, &input)
                .err()
                .map(|error| Mismatch::Catalog { actual, error }));
        }
    }
    Ok(Some(Mismatch::Changed(actual)))
}

fn image_digest(input: &mut File) -> std::io::Result<[u8; 32]> {
    let mut hash = Sha256::new();
    let mut buffer = [0_u8; 8192];
    loop {
        let count = input.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
    }
    Ok(hash.finalize().into())
}

pub(super) const CONTROLLER: GUID = GUID::from_u128(0x23650f94_13b8_4f39_b2c3_817e6564a756);
pub(super) const BROKER_HOST: GUID =
    GUID::from_u128(0x4075b76f_fcdc_43b6_b0b9_5a005b38b335);

pub(super) const MESSAGES: GUID = GUID::from_u128(0x0363215c_3b87_4c3d_8300_ff3fd3e02b91);

pub(super) const ACRYLIC: GUID = GUID::from_u128(0x85d88658_cfdb_4f51_ad06_4dac60cb5afb);
pub(super) const MONITORS: GUID = GUID::from_u128(0x205447d9_4af1_4f97_a773_e10ff2e44ead);

pub(super) const HOOKS: GUID = GUID::from_u128(0xf94cdf40_02d6_4e79_89f7_b5357f3b1a39);
pub(super) const SETTINGS: GUID = GUID::from_u128(0xa919ea73_490e_4d5c_9ba7_97cbc73119fe);
pub(super) const ENVIRONMENT: GUID =
    GUID::from_u128(0x8f70ded9_9e4e_4cd1_8547_c83666d055e3);
pub(super) const NOTIFICATIONS: GUID =
    GUID::from_u128(0xa894ca92_2e31_4af2_bc7e_41079a8e5be9);

pub(super) struct Image {
    pub(super) file: &'static str,
    pub(super) digest: [u8; 32],
}

pub(super) const TWINUI: Image = Image {
    file: "twinui.dll",
    digest: [
        0x06, 0xbd, 0xc4, 0x7d, 0x35, 0x42, 0x46, 0x6c, 0x2a, 0x78, 0xf6, 0xd8, 0x4e, 0x65,
        0x42, 0xeb, 0xd8, 0xe3, 0x99, 0xd1, 0xea, 0x6c, 0xdd, 0x28, 0x52, 0xa7, 0xa6, 0x59,
        0xb1, 0x72, 0x28, 0xa8,
    ],
};

pub(super) const PCSHELL: Image = Image {
    file: "twinui.pcshell.dll",
    digest: [
        0x9f, 0x86, 0xcd, 0xea, 0x28, 0xfa, 0xb3, 0xab, 0x28, 0x7e, 0xbc, 0x93, 0xea, 0x70,
        0xf4, 0xe9, 0xbf, 0xff, 0xe4, 0x40, 0x95, 0xb1, 0x4f, 0xc2, 0x9e, 0x97, 0x3e, 0x48,
        0xf8, 0x57, 0xc0, 0x0e,
    ],
};

pub(super) const SHELL32: Image = Image {
    file: "shell32.dll",
    digest: [
        0x89, 0x6f, 0x4a, 0xeb, 0x5b, 0x66, 0x23, 0x16, 0xc2, 0x7d, 0x1c, 0xbb, 0xe1, 0x1a,
        0xf1, 0x6f, 0xd9, 0xd7, 0xcb, 0xb8, 0xb0, 0xc9, 0x20, 0x47, 0xdd, 0x90, 0xe9, 0xf2,
        0x0e, 0x98, 0x6c, 0xe3,
    ],
};
pub(super) const KERNEL: Image = Image {
    file: "win32kfull.sys",
    digest: [
        0x78, 0xfd, 0x66, 0xf8, 0xdb, 0x8f, 0x12, 0x0f, 0x92, 0x1c, 0x16, 0x29, 0x15, 0x38,
        0x87, 0xc8, 0xd0, 0xe7, 0xb4, 0xd4, 0x00, 0x70, 0xdf, 0x6c, 0xd2, 0x7e, 0xef, 0xe2,
        0xa3, 0xd6, 0xfa, 0x37,
    ],
};
pub(super) const APP_MODEL: Image = Image {
    file: "Windows.ApplicationModel.dll",
    digest: [
        0x1e, 0xee, 0x4d, 0xe6, 0x83, 0xc7, 0x99, 0xd1, 0x0a, 0x37, 0xad, 0x87, 0xe7, 0x87,
        0xd9, 0xc9, 0x3b, 0x49, 0x88, 0x26, 0x64, 0x3d, 0x41, 0x35, 0x4d, 0xca, 0x47, 0x0a,
        0xd0, 0x24, 0x15, 0xbf,
    ],
};
pub(super) const STATICS: &str = "Windows.ApplicationModel.Internal.StartupTaskInternal";
pub(super) const ACTIVATOR: &str = "Windows.ApplicationModel.Internal.StartupTaskActivator";
pub(super) const PROVIDER: Image = Image {
    file: "Windows.ImmersiveShell.ServiceProvider.dll",
    digest: [
        0x11, 0x3d, 0x14, 0xfa, 0xfe, 0xe8, 0x70, 0xda, 0xba, 0xb6, 0x19, 0x35, 0x0a, 0xb1,
        0xe4, 0xa5, 0x57, 0x21, 0x2b, 0xdc, 0xf7, 0xde, 0xdf, 0x6d, 0x59, 0x7c, 0xe7, 0xe4,
        0x51, 0x21, 0x94, 0x76,
    ],
};

pub(super) fn winrt_registered(class: &str, path: &Path) -> Result<bool> {
    let key = windows_registry::LOCAL_MACHINE.open(format!(
        r"SOFTWARE\Microsoft\WindowsRuntime\ActivatableClassId\{class}"
    ))?;
    Ok(key.get_u32("ActivationType")? == 0
        && key
            .get_string("DllPath")?
            .eq_ignore_ascii_case(&path.to_string_lossy()))
}

#[cfg(debug_assertions)]
fn verify_lab(image: &Image, classes: &[GUID]) -> Result<()> {
    let file = image.file;
    let path = super::windows_directory()?.join("System32").join(file);
    for class in classes {
        if !registered(class, file, &path)? {
            return Err(format!("Unexpected registration for {file}").into());
        }
    }
    if mismatch(&path, file, image.digest)?.is_some() {
        return Err(format!("Unverified Windows build for {file}").into());
    }
    Ok(())
}

#[cfg(debug_assertions)]
pub(super) fn verify_twinui(classes: &[GUID]) -> Result<()> {
    verify_lab(&TWINUI, classes)
}

#[cfg(debug_assertions)]
pub(super) fn verify_pcshell(classes: &[GUID]) -> Result<()> {
    verify_lab(&PCSHELL, classes)
}
