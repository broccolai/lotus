//! Exact-module Microsoft symbol resolution for private Windows entry points.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::{fs, io};

use object::Object;
use pdb::{FallibleIterator, SymbolData};
use windows::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW};

// Only retain addresses used by the shell. Each lookup is tied to one
// module and the verified PDB bytes can be dropped before the STA pumps.
type Index = HashMap<&'static [u8], Option<Result<usize, &'static str>>>;

struct Module {
    name: &'static str,
    wanted: &'static [&'static str],
    loaded: OnceLock<ModuleSymbols>,
}

struct ModuleSymbols {
    base: usize,
    resolved: Index,
}

pub(crate) struct Symbol {
    module: &'static Module,
    name: &'static str,
}

macro_rules! symbols {
    ($module:ident, $dll:literal, $($id:ident => $name:literal),+ $(,)?) => {
        static $module: Module = Module {
            name: $dll,
            wanted: &[$($name),+],
            loaded: OnceLock::new(),
        };
        $(pub(crate) const $id: Symbol = Symbol { module: &$module, name: $name };)+
    };
}

symbols! {
    PROVIDER, "Windows.ImmersiveShell.ServiceProvider.dll",
    START_CONTROLLER => "?Start@CImmersiveShellController@@UEAAJXZ",
}

symbols! {
    PCSHELL, "twinui.pcshell.dll",
    CREATE_CONTROLLER => "?CreateImmersiveShellController@CImmersiveShellBuilder@@UEAAJPEAPEAUIImmersiveShellController@@@Z",
    SHOULD_CREATE => "?ShouldCreateComponent@CImmersiveShellCreationBehavior@@UEAAJIPEAHPEAU_GUID@@@Z",
    BAND_IMPORT => "__imp_CreateWindowInBand",
    BAND_DELAY => "__imp_load_CreateWindowInBand",
    GET_FRAME => "?GetFrame@CApplicationFrameService@@UEAAJPEBGKPEAPEAUIApplicationFrameProxy@@@Z",
    APP_GLOBALS => "?g_pIAMGlobals@CApplicationManagerUtility@@3PEAVCIAMGlobals@@EA",
    FRAME_SERVICE => "?CApplicationFrameService_CreateInstance@@YAJPEAUIImmersiveApplicationManagerInternal@@AEBU_GUID@@PEAPEAX@Z",
    COMPLETE_FRAME => "?CompleteInitialization@CApplicationFrameService@@UEAAJPEAUIServiceProvider@@@Z",
    ENSURE_FRAME => "?EnsureFramePool@CApplicationFrameService@@UEAAJXZ",
    DISCOVER => "?WindowDiscoveredFromShellHook@UwpWindowWrapperBase@@UEAAXPEAUHWND__@@@Z",
    VISIBILITY => "?VisibilityChanged@UwpWindowWrapperBase@@UEAAXW4EventPhase@@W4Visibility@@@Z",
    PRESENTATION_READY => "?HandlePresentationReadinessChange@UwpWindowWrapperBase@@UEAAX_K@Z",
    CLOAK => "?SetShellCloak@UwpWindowWrapperBase@@UEAAJW4__MIDL___MIDL_itf_privilegedoperations_0000_0002_0001@@@Z",
    FOREGROUND => "?SetForegroundWindow@UwpWindowWrapperBase@@UEAAJXZ",
    FRAME_WINDOW => "?SetFrameWindow@UwpWindowWrapperBase@@UEAAJPEAUHWND__@@W4__MIDL___MIDL_itf_ntuserviewmanagerinterop_0000_0002_0001@@@Z",
    SIZE => "?SetSize@UwpWindowWrapperBase@@UEAAJUSize@Foundation@Windows@@@Z",
    POSITION => "?SetPosition@CApplicationFrameWrapper@@UEAAJPEAUIApplicationViewPosition@@@Z",
    MAKE_POSITION => "??$MakeAndInitialize@VCCommonApplicationViewPosition@@UIApplicationViewPosition@@AEAUtagRECT@@@Details@WRL@Microsoft@@YAJPEAPEAUIApplicationViewPosition@@AEAUtagRECT@@@Z",
    GET_FRAME_WINDOW => "?GetFrameWindow@CApplicationFrameWrapper@@UEAAJPEAPEAUHWND__@@@Z",
    PRESENTED_WINDOW => "?SetPresentedWindow@CApplicationFrameWrapper@@UEAAJPEAUHWND__@@@Z",
    APPLICATION_ID => "?SetApplicationId@CApplicationFrameWrapper@@UEAAJPEBGH@Z",
    FIT => "?FitToWorkArea@CApplicationFrameWrapper@@UEAAJXZ",
    GET_FRAME_HWND => "?GetFrameHwnd@UwpWindowWrapperBase@@UEAAPEAUHWND__@@XZ",
    DISPATCHER => "??_7UwpWindowEventDispatcher@@6B@",
    WEAK_DISPATCHER => "??_7UwpWindowEventDispatcher@@6BIWeakReferenceSource@@@",
    COLLECTION => "??_7UwpWindowEventDispatcher@@6BINtUserViewWrapperCollection@@@",
    WRAPPER => "??_7UwpWindowWrapper@@6B?$ChainInterfaces@UIUwpWindowWrapperInternal@@UIWindowWrapper@ViewManagerInterop@Shell@Internal@Windows@@VNil@Details@WRL@Microsoft@@V789Microsoft@@V789Microsoft@@V789Microsoft@@V789Microsoft@@V789Microsoft@@V789Microsoft@@V789Microsoft@@@WRL@Microsoft@@@",
}

impl Symbol {
    fn resolve(&self) -> Result<(usize, usize), String> {
        let module = self.module;
        let loaded = if let Some(loaded) = module.loaded.get() {
            loaded
        } else {
            // Do not cache failures such as a module not yet loaded.
            let resolved = load(module.name, module.wanted)?;
            module.loaded.get_or_init(|| resolved)
        };
        let rva = loaded
            .resolved
            .get(self.name.as_bytes())
            .copied()
            .flatten()
            .ok_or_else(|| format!("symbol {} is absent from PDB", self.name))?
            .map_err(|error| format!("{}: {error}", self.name))?;
        Ok((loaded.base, rva))
    }

    pub(crate) fn address(&self) -> Result<usize, String> {
        let (base, rva) = self.resolve()?;
        base.checked_add(rva)
            .ok_or_else(|| "symbol address overflow".into())
    }

    pub(crate) fn rva(&self) -> Result<usize, String> {
        self.resolve().map(|(_, rva)| rva)
    }
}

fn load(
    module_name: &str,
    wanted: &'static [&'static str],
) -> Result<ModuleSymbols, String> {
    let wide: Vec<u16> = module_name.encode_utf16().chain([0]).collect();
    let handle = unsafe { GetModuleHandleW(windows::core::PCWSTR(wide.as_ptr())) }
        .map_err(|error| format!("get loaded module {module_name}: {error}"))?;
    let mut path = vec![0u16; 32_768];
    let length = unsafe { GetModuleFileNameW(Some(handle), &mut path) } as usize;
    if length == 0 || length == path.len() {
        return Err(format!("get path for loaded module {module_name}"));
    }
    let image_path = PathBuf::from(String::from_utf16_lossy(&path[..length]));
    let image = fs::read(&image_path)
        .map_err(|error| format!("read {}: {error}", image_path.display()))?;
    let pe = object::File::parse(image.as_slice())
        .map_err(|error| format!("parse {}: {error}", image_path.display()))?;
    let codeview = pe
        .pdb_info()
        .map_err(|error| format!("read CodeView record: {error}"))?
        .ok_or_else(|| format!("{} has no CodeView record", image_path.display()))?;
    let pdb_name = Path::new(
        std::str::from_utf8(codeview.path()).map_err(|_| "PDB path is not UTF-8")?,
    )
    .file_name()
    .ok_or("CodeView record has no PDB filename")?
    .to_string_lossy()
    .into_owned();
    let image_age = codeview.age();
    let key = symbol_key(codeview.guid(), image_age);
    drop(image);
    let file = SYMBOL_FILES
        .iter()
        .find(|entry| entry.key == key && entry.name.eq_ignore_ascii_case(&pdb_name))
        .ok_or_else(|| format!("unsupported symbol identity {key}"))?;
    let bytes = file.read_verified()?;
    Ok(ModuleSymbols {
        base: handle.0 as usize,
        resolved: index_pdb(&bytes, &key, image_age, wanted)?,
    })
}

struct SymbolFile {
    name: &'static str,
    key: &'static str,
    digest: &'static str,
}

const SYMBOL_FILES: &[SymbolFile] = &[
    SymbolFile {
        name: "twinui.pcshell.pdb",
        key: "21EBF8C7535EEFCFFBA43869628C0C281",
        digest: "4AD8DC221EEE815D5BC8AFB3AE02EFB6A24928245832DDE87ADBD82F762E2579",
    },
    SymbolFile {
        name: "Windows.ImmersiveShell.ServiceProvider.pdb",
        key: "2A31853F6F12197771A606FD8E9F08571",
        digest: "16312B262383EDC41C11234E84B94D730936DF6A483FD2646BBD84CBB4AA020D",
    },
];

impl SymbolFile {
    fn read_verified(&self) -> Result<Vec<u8>, String> {
        use sha2::{Digest, Sha256};
        let path = symbol_cache()?
            .join(self.name)
            .join(self.key)
            .join(self.name);
        let bytes = fs::read(path).map_err(|err| format!("read {}: {err}", self.name))?;
        let digest = Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect::<String>();
        if digest != self.digest {
            return Err(format!("invalid symbol digest for {}", self.name));
        }
        Ok(bytes)
    }
}

/// Check the files before a sign-in attempt. The consumer still verifies its
/// own bytes against the loaded image, even when this check succeeds.
pub fn verify_symbol_cache() -> Result<(), String> {
    for file in SYMBOL_FILES {
        file.read_verified()?;
    }
    Ok(())
}

fn symbol_cache() -> Result<PathBuf, String> {
    let root = std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA is unavailable")?;
    Ok(PathBuf::from(root).join("Lotus").join("native-symbols"))
}

fn symbol_key(guid: [u8; 16], age: u32) -> String {
    format!(
        "{:08X}{:04X}{:04X}{}{:X}",
        u32::from_le_bytes(guid[0..4].try_into().unwrap()),
        u16::from_le_bytes(guid[4..6].try_into().unwrap()),
        u16::from_le_bytes(guid[6..8].try_into().unwrap()),
        guid[8..]
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect::<String>(),
        age,
    )
}

fn index_pdb(
    bytes: &[u8],
    key: &str,
    image_age: u32,
    wanted: &'static [&'static str],
) -> Result<Index, String> {
    let file = io::Cursor::new(bytes);
    let mut pdb = pdb::PDB::open(file).map_err(|error| format!("parse PDB: {error}"))?;
    let info = pdb
        .pdb_information()
        .map_err(|error| format!("read PDB identity: {error}"))?;
    let guid = info.guid.to_string().replace('-', "").to_uppercase();
    let expected_guid = &key[..32];
    if guid != expected_guid || info.age < image_age {
        return Err(format!("cached PDB identity does not match {key}"));
    }
    let mut index: Index = wanted.iter().map(|name| (name.as_bytes(), None)).collect();
    let mut remaining = index.len();
    let address_map = pdb.address_map().map_err(|error| error.to_string())?;
    let table = pdb.global_symbols().map_err(|error| error.to_string())?;
    let mut symbols = table.iter();
    while let Some(symbol) = symbols.next().map_err(|error| error.to_string())? {
        let (offset, name) = match symbol.parse().map_err(|error| error.to_string())? {
            SymbolData::Public(data) => (data.offset, data.name),
            SymbolData::Procedure(data) => (data.offset, data.name),
            SymbolData::Data(data) => (data.offset, data.name),
            _ => continue,
        };
        if let Some(slot @ None) = index.get_mut(name.as_bytes()) {
            *slot = Some(
                offset
                    .to_rva(&address_map)
                    .map(|rva| rva.0 as usize)
                    .ok_or("missing image RVA"),
            );
            remaining -= 1;
            if remaining == 0 {
                break;
            }
        }
    }
    Ok(index)
}
