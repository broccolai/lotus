//! Only use private shell interfaces with the inspected System32 registrations.
use std::fs::File;
use std::io::Read;

use sha2::{Digest, Sha256};
use windows::core::GUID;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub(super) const MESSAGES: GUID = GUID::from_u128(0x0363215c_3b87_4c3d_8300_ff3fd3e02b91);

pub(super) fn verify(classes: &[GUID], file: &str, digest: [u8; 32]) -> Result<()> {
    verify_one_of(classes, file, &[digest])
}

/// Each digest covers a reviewed implementation of the same interface.
/// A Windows release number alone never identifies the installed binary.
pub(super) fn verify_one_of(
    classes: &[GUID],
    file: &str,
    digests: &[[u8; 32]],
) -> Result<()> {
    let path = super::windows_directory()?.join("System32").join(file);
    let relative = format!(r"%SystemRoot%\System32\{file}");
    for class in classes {
        let key = windows_registry::CLASSES_ROOT
            .open(format!(r"CLSID\{{{class:?}}}\InprocServer32"))?;
        let location = key.get_string("")?;
        if !location.eq_ignore_ascii_case(&relative)
            && !location.eq_ignore_ascii_case(&path.to_string_lossy())
        {
            return Err(format!("Unexpected registration for {file}").into());
        }
    }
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
    let actual: [u8; 32] = hash.finalize().into();
    if !digests.contains(&actual) {
        return Err(format!("Unverified Windows build for {file}").into());
    }
    Ok(())
}

pub(super) const ACRYLIC: GUID = GUID::from_u128(0x85d88658_cfdb_4f51_ad06_4dac60cb5afb);
pub(super) const MONITORS: GUID = GUID::from_u128(0x205447d9_4af1_4f97_a773_e10ff2e44ead);

pub(super) const HOOKS: GUID = GUID::from_u128(0xf94cdf40_02d6_4e79_89f7_b5357f3b1a39);
pub(super) const SETTINGS: GUID = GUID::from_u128(0xa919ea73_490e_4d5c_9ba7_97cbc73119fe);
pub(super) const ENVIRONMENT: GUID =
    GUID::from_u128(0x8f70ded9_9e4e_4cd1_8547_c83666d055e3);
pub(super) const NOTIFICATIONS: GUID =
    GUID::from_u128(0xa894ca92_2e31_4af2_bc7e_41079a8e5be9);
pub(super) fn verify_twinui(classes: &[GUID]) -> Result<()> {
    verify(
        classes,
        "twinui.dll",
        [
            0x75, 0x17, 0x67, 0x6f, 0x7c, 0xb1, 0x02, 0x4e, 0x86, 0xb6, 0x1f, 0x5e, 0xcc,
            0xa2, 0xc9, 0x48, 0x9f, 0x84, 0x1e, 0xe6, 0x95, 0xf6, 0xfc, 0xd5, 0xb0, 0x93,
            0x2d, 0x49, 0xc7, 0x1d, 0xe2, 0xb4,
        ],
    )
}

pub(super) fn verify_shell() -> Result<()> {
    verify_twinui(&[MESSAGES])?;
    verify_pcshell(&[ACRYLIC])
}

pub(super) fn verify_trial_classes() -> Result<()> {
    verify_twinui(&[MESSAGES, MONITORS, HOOKS, SETTINGS, NOTIFICATIONS])?;
    verify_pcshell(&[ACRYLIC, ENVIRONMENT])
}

pub(super) fn verify_pcshell(classes: &[GUID]) -> Result<()> {
    verify(
        classes,
        "twinui.pcshell.dll",
        [
            0x72, 0xd8, 0x17, 0x8d, 0x3f, 0x27, 0xc6, 0x5b, 0x73, 0x65, 0xec, 0x23, 0xec,
            0xda, 0xab, 0x80, 0xde, 0x6f, 0x6d, 0x3b, 0x70, 0xb3, 0x6b, 0x40, 0x48, 0x34,
            0x4d, 0xb7, 0x05, 0x0b, 0x95, 0x06,
        ],
    )
}
