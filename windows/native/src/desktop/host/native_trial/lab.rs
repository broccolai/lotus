//! Disposable guest only. Freeze the same selection for the controller and
//! monitor proxy before Windows can ask either for its component count.
use std::path::Path;
use std::sync::OnceLock;

use windows::core::GUID;

use super::selection::COMPONENTS;
use super::{Result, verified};

type Component = (GUID, &'static str);
static TRIAL: OnceLock<Vec<Component>> = OnceLock::new();

pub(super) fn components() -> &'static [Component] {
    TRIAL.get().map_or(&COMPONENTS, Vec::as_slice)
}

pub(in crate::desktop::host) fn is_disposable_guest() -> Result<bool> {
    let root = Path::new(r"C:\LotusLab");
    if !root.join("guest-only").is_file() {
        return Ok(false);
    }
    let machine = windows_registry::LOCAL_MACHINE
        .open(r"SYSTEM\CurrentControlSet\Control\ComputerName\ActiveComputerName")?
        .get_string("ComputerName")?;
    Ok(machine == "LOTUSLAB")
}

pub(super) fn prepare() -> Result<()> {
    let root = Path::new(r"C:\LotusLab");
    if std::env::current_exe()? != root.join("lotus-shell.exe")
        || !root.join("component.txt").try_exists()?
    {
        return Ok(());
    }
    if !is_disposable_guest()? {
        return Err("Extra components require the disposable Lotus guest".into());
    }
    let slot = std::fs::read_to_string(root.join("component.txt"))?;
    if slot.trim() == "without-broker" {
        let baseline = &COMPONENTS[..COMPONENTS.len() - 1];
        if TRIAL.get_or_init(|| baseline.to_vec()) != baseline {
            return Err("Guest component changed during the trial".into());
        }
        return Ok(());
    }
    let mut list = COMPONENTS.to_vec();
    let mut twinui = Vec::new();
    let mut pcshell = Vec::new();
    for number in batch(slot.trim())? {
        let (id, name, library) = candidate(number)?;
        let class = GUID::from_u128(id);
        match library {
            Library::TwinUi => twinui.push(class),
            Library::PcShell => pcshell.push(class),
        }
        list.push((class, name));
    }
    if !twinui.is_empty() {
        verified::verify_twinui(&twinui)?;
    }
    if !pcshell.is_empty() {
        verified::verify_pcshell(&pcshell)?;
    }
    if TRIAL.get_or_init(|| list.clone()) != &list {
        return Err("Guest component changed during the trial".into());
    }
    Ok(())
}

// Only pre-reviewed groups and their individual members, never arbitrary CLSIDs.
// Keep the previously successful groups intact and in the same order.
// Compare this exact cohort against one previously failed addition per boot.
const COHORT: [u8; 28] = [
    5, 27, 30, 46, 53, 54, 58, 59, 60, 75, 78, 87, 88, 90, 108, 116, 127, 138, 140, 143,
    23, 124, 125, 33, 35, 42, 84, 146,
];
const RETEST: [u8; 31] = [
    10, 20, 25, 26, 39, 43, 45, 57, 65, 66, 67, 76, 77, 83, 85, 86, 94, 95, 96, 99, 100,
    101, 103, 104, 107, 115, 118, 132, 141, 142, 144,
];

fn batch(label: &str) -> Result<Vec<u8>> {
    if label == "cohort" {
        return Ok(COHORT.to_vec());
    }
    if let Some(suffix) = label.strip_prefix("cohort-") {
        let number = suffix.parse()?;
        if !RETEST.contains(&number) {
            return Err("Unknown guest comparison".into());
        }
        let mut slots = COHORT.to_vec();
        slots.push(number);
        return Ok(slots);
    }
    Ok(match label {
        "media" => vec![25, 26, 144],
        "focus" => vec![54, 118, 127],
        "display" => vec![43, 107, 143],
        "dialogs" => vec![96, 99],
        "language" => vec![23, 124, 125],
        "access" => vec![20, 95],
        "gestures" => vec![88, 90, 142],
        "geometry" => vec![66, 67, 86],
        "overlay" => vec![76, 77],
        "fullscreen" => vec![39, 75, 116],
        "motion" => vec![46, 103, 115],
        "tabs" => vec![140, 141],
        "activation" => vec![33, 35, 42],
        "compat" => vec![57, 59, 85],
        "apps" => vec![58, 60, 100],
        "settings" => vec![30, 83],
        "sharing" => vec![53, 65],
        "drop" => vec![101, 138],
        "discovery" => vec![84, 146],
        "tablet" => vec![45, 78],
        "alerts" => vec![24, 27, 29],
        _ => vec![label.parse()?],
    })
}

#[derive(Clone, Copy)]
enum Library {
    TwinUi,
    PcShell,
}

fn candidate(number: u8) -> Result<(u128, &'static str, Library)> {
    CANDIDATES
        .iter()
        .find(|entry| entry.0 == number)
        .map(|&(_, id, name, library)| (id, name, library))
        .ok_or_else(|| "Unknown guest component".into())
}

// Global slots from docs/windows-shell-components.md for the hash-pinned build.
const CANDIDATES: &[(u8, u128, &str, Library)] = &[
    (
        5,
        0x43a1bb0e_2ce9_405c_8799_12e7d7550d3f,
        "Raw Input Provider",
        Library::TwinUi,
    ),
    (
        10,
        0x0cd069cf_ac9b_41f4_9571_3a95a62c36a1,
        "Window Management Events",
        Library::TwinUi,
    ),
    (
        20,
        0xb11cd547_573e_4d53_8719_d55634e3f458,
        "Accessibility Dock",
        Library::TwinUi,
    ),
    (
        23,
        0x4ff787e6_9a86_4ba3_bed9_8019a2b4be1c,
        "Input Host Layout",
        Library::TwinUi,
    ),
    (
        24,
        0x0f7650ee_9afa_47b4_9be7_f74d9d3c41d7,
        "shell notifier",
        Library::TwinUi,
    ),
    (
        25,
        0xa1ebdbd0_e4ba_4db3_8df6_c91534061ef4,
        "Audio Flyout Controller",
        Library::TwinUi,
    ),
    (
        26,
        0xe19ff627_4c38_406d_9b4a_7973e0f539ba,
        "Playback Manager",
        Library::TwinUi,
    ),
    (
        27,
        0x1add3454_9cd8_449b_8777_341dac8a3b0a,
        "notification manager",
        Library::TwinUi,
    ),
    (
        29,
        0x4bb24bc2_abfd_433d_935f_5950b42a4b3f,
        "session idle detector",
        Library::TwinUi,
    ),
    (
        30,
        0x3c4059b0_fb29_4eba_9947_289e0d824e64,
        "Settings Flow",
        Library::TwinUi,
    ),
    (
        33,
        0xe7de514c_bbbc_41d4_8838_4bb0fe21229a,
        "Activation Error Popup Factory",
        Library::TwinUi,
    ),
    (
        35,
        0x7c48d08b_0da5_4ba4_9c6e_4bb65deb2005,
        "SplashScreen IconicBitmap",
        Library::TwinUi,
    ),
    (
        39,
        0x8e871b70_0f3d_4605_8919_89a7acba199c,
        "Global Rude Window Manager",
        Library::TwinUi,
    ),
    (
        42,
        0xc985df59_a91b_446b_93c3_fb2705d529bc,
        "ImmersiveSplashScreen",
        Library::TwinUi,
    ),
    (
        43,
        0x3a66787a_8b15_4321_a09d_6e862d2dd2d4,
        "Projection Manager",
        Library::TwinUi,
    ),
    (
        45,
        0x5c9ea9aa_5541_49c5_97c4_781b1e720f5c,
        "Tablet Mode Controller",
        Library::TwinUi,
    ),
    (
        46,
        0xaca965c4_d406_4531_b6d9_c099d5d8edea,
        "App Transition Manager",
        Library::PcShell,
    ),
    (
        53,
        0x631e88e6_45c5_40dc_b2d4_28b732e45f96,
        "PlayToReceiver Manager",
        Library::TwinUi,
    ),
    (
        54,
        0xca80be9f_02db_4b14_9b52_a72d27b5fbf5,
        "Quiet Hours Manager Shell Service",
        Library::TwinUi,
    ),
    (
        57,
        0xad7572ad_86a5_4211_bc54_a438e550a740,
        "Application PreLaunch Notifications",
        Library::TwinUi,
    ),
    (
        58,
        0x727af81a_cacf_4e37_9df7_a22ed974f298,
        "Application Data Persistence",
        Library::TwinUi,
    ),
    (
        59,
        0x72d633ff_401e_4ab4_bf80_143e4e907407,
        "Applicability Cache Monitor",
        Library::TwinUi,
    ),
    (
        60,
        0xc5b454cd_3ca1_4b3a_a1d0_2cb5cd6bd985,
        "Application Targeting Tracker",
        Library::TwinUi,
    ),
    (
        65,
        0x586d1936_bc46_4f9c_bf65_77c95ad9d9ad,
        "Share Platform Host",
        Library::TwinUi,
    ),
    (
        66,
        0xfa996453_47cf_4e5a_8df6_67f93a046ebb,
        "Window Size Converter",
        Library::TwinUi,
    ),
    (
        67,
        0x99acf7f6_ef55_4ef9_8e27_3b784a6b4639,
        "Shell Positioner Manager",
        Library::PcShell,
    ),
    (
        75,
        0x19198abd_d4b9_4e14_b156_725f85205f0f,
        "Full Screen Manager",
        Library::PcShell,
    ),
    (
        76,
        0x0c657d21_ce8e_4d86_aeeb_63ffbc70846d,
        "Compact Overlay Manager",
        Library::TwinUi,
    ),
    (
        77,
        0x7b134486_8b58_4802_a6ae_1a5e708dbcc6,
        "Compact Overlay Positioner",
        Library::TwinUi,
    ),
    (
        78,
        0xd8a04f01_4570_45cc_bffa_37c79cf7208c,
        "Chrome Controls",
        Library::TwinUi,
    ),
    (
        83,
        0x2e8fcb18_a0ee_41ad_8ef8_77fb3a370ca5,
        "ShellExperienceManagerFactory",
        Library::TwinUi,
    ),
    (
        84,
        0x4f37e3a9_1d2b_42ab_a5b0_31fc05627def,
        "Shell Feedback Service",
        Library::TwinUi,
    ),
    (
        85,
        0xdef065bd_a9fa_402b_8775_ab48d88775db,
        "Compatibility Policy Manager",
        Library::TwinUi,
    ),
    (
        86,
        0xec05b81f_ec57_47c9_a6ce_eebc9b35861b,
        "Override Scaling",
        Library::TwinUi,
    ),
    (
        87,
        0x92e86c6f_d59a_4c1e_b3db_177ea0b5394a,
        "ScreenShooter",
        Library::TwinUi,
    ),
    (
        88,
        0x1d78abf5_19b5_4290_a7e3_620748b8307e,
        "PenSignalManager",
        Library::TwinUi,
    ),
    (
        90,
        0x3e6147c9_902b_48ba_b1b8_5b1ffd874fb2,
        "Touchpad Gesture Provider",
        Library::TwinUi,
    ),
    (
        94,
        0xf580a09b_ea6e_4d83_9a03_add6cb756ab3,
        "touch keyboard experience",
        Library::PcShell,
    ),
    (
        95,
        0xd69df9c0_ded9_4290_958f_93e82ea6a146,
        "AccessibilityExperienceManager",
        Library::PcShell,
    ),
    (
        96,
        0x3279762a_c6c8_4274_a2fb_fd390daeb7e7,
        "ModalWindowExperienceManager",
        Library::TwinUi,
    ),
    (
        99,
        0xae6c819b_3a9b_4261_b4e5_14285ec46705,
        "DialogManager",
        Library::TwinUi,
    ),
    (
        100,
        0x39472c07_79c6_4924_96e6_41f699cbad9c,
        "ShellTargetingTracker",
        Library::TwinUi,
    ),
    (
        101,
        0x4bf684f8_3d29_4403_810d_494e72c4291b,
        "Shell Drop Target",
        Library::TwinUi,
    ),
    (
        103,
        0x0794b86d_0158_4ec1_8d52_e4025dce746a,
        "Transition Coordinator",
        Library::TwinUi,
    ),
    (
        104,
        0x242a95a9_8d6c_4974_a5da_d9b6c9e619b8,
        "Joint Resize",
        Library::PcShell,
    ),
    (
        107,
        0xbf3408bb_e44d_43ce_9267_03e2bd9ea52d,
        "Desktop Blue Light Reduction Manager",
        Library::PcShell,
    ),
    (
        108,
        0xcc2eb4a6_2558_43e2_860a_552196f58157,
        "StoreFront Helper",
        Library::TwinUi,
    ),
    (
        115,
        0x188890a9_efc6_4b11_8e76_d8579f739e86,
        "ViewPresentationMediator",
        Library::PcShell,
    ),
    (
        116,
        0xef30ffee_87d2_414c_985d_473ca38d707e,
        "EmulatedFullScreenManager",
        Library::PcShell,
    ),
    (
        118,
        0x157d9a5f_5139_4ad7_ac07_6e8b996fe99f,
        "Quiet Hours (Focus Assist) Shell Service",
        Library::TwinUi,
    ),
    (
        124,
        0x2e836d29_9a10_4af3_a00b_2d524afd6265,
        "InputSwitcherManager",
        Library::PcShell,
    ),
    (
        125,
        0x24e3dedc_5e43_4441_86a9_8e008a4fc7d1,
        "ImeContextMenuManager",
        Library::PcShell,
    ),
    (
        127,
        0x7cefd1e5_502a_428c_a8c2_6d31dae7008f,
        "FocusSessionComponent",
        Library::PcShell,
    ),
    (
        132,
        0xe2decfdb_ba0a_46f9_9452_8218c1a9ae45,
        "Notes Manager",
        Library::TwinUi,
    ),
    (
        138,
        0x9b1d2710_8aee_4b64_b5db_0f1086a63877,
        "DragDropSimulatorComponent class",
        Library::PcShell,
    ),
    (
        140,
        0xd274437f_cb24_4d9d_9dfc_e17ac3902a47,
        "WindowTabHost",
        Library::PcShell,
    ),
    (
        141,
        0x716be2a0_d1cd_4fdb_9528_785c2866c6a5,
        "TaskGroupsComponent",
        Library::PcShell,
    ),
    (
        142,
        0x2a40e1f0_4d5f_4169_a4df_fa1cf553ced2,
        "Touch Gesture Component",
        Library::PcShell,
    ),
    (
        143,
        0xeee7ee4e_1e69_41b1_bdd5_a2fa3af1279f,
        "ThemeCoordinator",
        Library::PcShell,
    ),
    (
        144,
        0x1a9a3900_6bc7_497f_86fe_36f6d2814c24,
        "NPSMDesktopShellComponent",
        Library::PcShell,
    ),
    (
        146,
        0xb2f053b6_daf6_403a_882b_e0fa5a93d3d6,
        "DiscoverabilityManager",
        Library::PcShell,
    ),
];
