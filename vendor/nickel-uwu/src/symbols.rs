//! Exact-module Microsoft symbol resolution for private Windows entry points.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::{fs, io};

use object::Object;
use pdb::{FallibleIterator, SymbolData};
use windows::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW};

struct ModuleSymbols {
    base: usize,
    pdb: Vec<u8>,
    resolved: Mutex<HashMap<String, usize>>,
}

static MODULES: OnceLock<Mutex<HashMap<String, Arc<ModuleSymbols>>>> = OnceLock::new();

pub(crate) fn address(module_name: &str, symbol: &str) -> Result<usize, String> {
    let module = module(module_name)?;
    if let Some(rva) = module.resolved.lock().unwrap().get(symbol).copied() {
        return module
            .base
            .checked_add(rva)
            .ok_or("symbol address overflow".into());
    }

    let rva = resolve_pdb_symbol(&module.pdb, symbol)?;
    {
        let mut resolved = module.resolved.lock().unwrap();
        resolved.insert(symbol.to_owned(), rva);
    }
    module
        .base
        .checked_add(rva)
        .ok_or("symbol address overflow".into())
}

pub(crate) fn rva(module_name: &str, symbol: &str) -> Result<usize, String> {
    let module = module(module_name)?;
    address(module_name, symbol)?
        .checked_sub(module.base)
        .ok_or("symbol precedes its module base".into())
}

fn module(module_name: &str) -> Result<Arc<ModuleSymbols>, String> {
    let modules = MODULES.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(module) = modules.lock().unwrap().get(module_name).cloned() {
        return Ok(module);
    }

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
    let key = symbol_key(codeview.guid(), codeview.age());
    let cache = symbol_cache()?.join(&pdb_name).join(&key);
    let pdb_path = cache.join(&pdb_name);
    use sha2::{Digest, Sha256};
    let expected = match key.as_str() {
        "06D692620003180BB9EE4DE2222CB6CF1" => {
            "5BE209D2A7B5A4C47296805496705EB460D65C5D7D90DD4A3AD8D6A6E4BF7789"
        }
        "F5766FA8FE27513AA1D64D6AC73DCE391" => {
            "CADE3CC8470138E071CC4B2E0970EEEC30A29F189F1934D91950CF8ACA5B51BD"
        }
        _ => return Err(format!("unsupported symbol identity {key}")),
    };
    let bytes = fs::read(&pdb_path).map_err(|err| format!("read {pdb_name}: {err}"))?;
    let digest: [u8; 32] = Sha256::digest(&bytes).into();
    if digest
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<String>()
        != expected
    {
        return Err(format!("invalid symbol digest for {pdb_name}"));
    }
    validate_pdb(&bytes, &key, codeview.age())?;
    let module = Arc::new(ModuleSymbols {
        base: handle.0 as usize,
        pdb: bytes,
        resolved: Mutex::new(HashMap::new()),
    });
    modules
        .lock()
        .unwrap()
        .insert(module_name.to_owned(), module.clone());
    Ok(module)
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

fn validate_pdb(bytes: &[u8], key: &str, image_age: u32) -> Result<(), String> {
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
    Ok(())
}

fn resolve_pdb_symbol(bytes: &[u8], wanted: &str) -> Result<usize, String> {
    let file = io::Cursor::new(bytes);
    let mut pdb = pdb::PDB::open(file).map_err(|error| format!("parse PDB: {error}"))?;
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
        if name.as_bytes() == wanted.as_bytes() {
            let rva = offset
                .to_rva(&address_map)
                .ok_or_else(|| format!("symbol {wanted} has no image RVA"))?;
            return Ok(rva.0 as usize);
        }
    }
    Err(format!("symbol {wanted} is absent from PDB"))
}
