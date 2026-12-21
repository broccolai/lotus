//! Only use private shell interfaces with the inspected System32 registrations.
use std::fs::File;
use std::io::Read;
use std::path::Path;

use sha2::{Digest, Sha256};
use windows::core::GUID;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub(super) const MESSAGES: GUID = GUID::from_u128(0x0363215c_3b87_4c3d_8300_ff3fd3e02b91);

pub(super) fn verify(classes: &[GUID], file: &str, digest: [u8; 32]) -> Result<()> {
    let path = super::windows_directory()?.join("System32").join(file);
    for class in classes {
        if !registered(class, file, &path)? {
            return Err(format!("Unexpected registration for {file}").into());
        }
    }
    if image_digest(&path)? != digest {
        return Err(format!("Unverified Windows build for {file}").into());
    }
    Ok(())
}

pub(super) fn registered(class: &GUID, file: &str, path: &Path) -> Result<bool> {
    let key = windows_registry::CLASSES_ROOT
        .open(format!(r"CLSID\{{{class:?}}}\InprocServer32"))?;
    let location = key.get_string("")?;
    let relative = format!(r"%SystemRoot%\System32\{file}");
    Ok(location.eq_ignore_ascii_case(&relative)
        || location.eq_ignore_ascii_case(&path.to_string_lossy()))
}

pub(super) fn image_digest(path: &Path) -> std::io::Result<[u8; 32]> {
    let mut hash = Sha256::new();
    let mut input = File::open(path)?;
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

impl Image {
    pub(super) fn verify(&self, classes: &[GUID]) -> Result<()> {
        verify(classes, self.file, self.digest)
    }
}

pub(super) const TWINUI: Image = Image {
    file: "twinui.dll",
    digest: [
        0x06, 0xbd, 0xc4, 0x7d, 0x35, 0x42, 0x46, 0x6c, 0x2a, 0x78, 0xf6, 0xd8, 0x4e, 0x65,
        0x42, 0xeb, 0xd8, 0xe3, 0x99, 0xd1, 0xea, 0x6c, 0xdd, 0x28, 0x52, 0xa7, 0xa6, 0x59,
        0xb1, 0x72, 0x28, 0xa8,
    ],
};

pub(super) fn verify_twinui(classes: &[GUID]) -> Result<()> {
    TWINUI.verify(classes)
}

pub(super) const MATERIAL_TWINUI: &[GUID] = &[MESSAGES];
pub(super) const MATERIAL_PCSHELL: &[GUID] = &[ACRYLIC];

pub(super) fn verify_shell() -> Result<()> {
    verify_twinui(MATERIAL_TWINUI)?;
    verify_pcshell(MATERIAL_PCSHELL)
}

pub(super) const TWINUI_CLASSES: &[GUID] =
    &[MESSAGES, MONITORS, HOOKS, SETTINGS, NOTIFICATIONS];
pub(super) const PCSHELL_CLASSES: &[GUID] = &[ACRYLIC, ENVIRONMENT];

pub(super) fn verify_trial_classes() -> Result<()> {
    verify_twinui(TWINUI_CLASSES)?;
    verify_pcshell(PCSHELL_CLASSES)
}

pub(super) const PCSHELL: Image = Image {
    file: "twinui.pcshell.dll",
    digest: [
        0x9f, 0x86, 0xcd, 0xea, 0x28, 0xfa, 0xb3, 0xab, 0x28, 0x7e, 0xbc, 0x93, 0xea, 0x70,
        0xf4, 0xe9, 0xbf, 0xff, 0xe4, 0x40, 0x95, 0xb1, 0x4f, 0xc2, 0x9e, 0x97, 0x3e, 0x48,
        0xf8, 0x57, 0xc0, 0x0e,
    ],
};

pub(super) fn verify_pcshell(classes: &[GUID]) -> Result<()> {
    PCSHELL.verify(classes)
}
