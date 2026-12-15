use lotus_framework_core::typography::font_faces;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWriteCreateFactory, IDWriteFactory, IDWriteFactory5,
    IDWriteFontCollection1, IDWriteInMemoryFontFileLoader,
};
use windows::core::{Error as WindowsError, IUnknown, Interface, w};

use crate::NativeError;

pub fn installed_font_families() -> Result<Vec<String>, NativeError> {
    let factory: IDWriteFactory =
        unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    let mut collection = None;
    unsafe { factory.GetSystemFontCollection(&raw mut collection, true)? };
    let collection = collection.ok_or_else(|| {
        WindowsError::new(
            windows::Win32::Foundation::E_FAIL,
            "DirectWrite returned no system font collection",
        )
    })?;

    let count = unsafe { collection.GetFontFamilyCount() };
    let mut names = Vec::with_capacity(count as usize);
    for index in 0..count {
        let family = unsafe { collection.GetFontFamily(index)? };
        let names_for_family = unsafe { family.GetFamilyNames()? };
        if let Some(name) = localized_name(&names_for_family)? {
            names.push(name);
        }
    }

    names.sort_unstable_by_key(|name| name.to_lowercase());
    names.dedup_by(|left, right| left.to_lowercase() == right.to_lowercase());
    Ok(names)
}

fn localized_name(
    names: &windows::Win32::Graphics::DirectWrite::IDWriteLocalizedStrings,
) -> Result<Option<String>, WindowsError> {
    let count = unsafe { names.GetCount() };
    if count == 0 {
        return Ok(None);
    }

    let mut index = 0;
    let mut found = windows::core::BOOL(0);
    unsafe { names.FindLocaleName(w!("en-us"), &raw mut index, &raw mut found)? };
    let index = if found.as_bool() {
        index
    } else {
        0
    };
    let length = unsafe { names.GetStringLength(index)? };
    let mut value = vec![0; usize::try_from(length).unwrap_or(0).saturating_add(1)];
    unsafe { names.GetString(index, &mut value)? };
    let value = String::from_utf16_lossy(&value[..usize::try_from(length).unwrap_or(0)]);
    Ok((!value.trim().is_empty()).then_some(value))
}

pub(crate) struct BundledFontCollection {
    collection: IDWriteFontCollection1,
    // Keep the loader registered until the collection has released its font files.
    _loader: RegisteredFontLoader,
}

struct RegisteredFontLoader {
    factory: IDWriteFactory,
    loader: IDWriteInMemoryFontFileLoader,
}

impl RegisteredFontLoader {
    fn create(factory: &IDWriteFactory5) -> Result<Self, WindowsError> {
        let base_factory: &IDWriteFactory = factory;
        let loader =
            unsafe { factory.CreateInMemoryFontFileLoader() }.map_err(|error| {
                WindowsError::new(error.code(), "Lotus could not create its font loader")
            })?;
        unsafe { base_factory.RegisterFontFileLoader(&loader) }.map_err(|error| {
            WindowsError::new(error.code(), "Lotus could not register its font loader")
        })?;

        Ok(Self {
            factory: base_factory.clone(),
            loader,
        })
    }
}

impl Drop for RegisteredFontLoader {
    fn drop(&mut self) {
        let _ = unsafe { self.factory.UnregisterFontFileLoader(&self.loader) };
    }
}

impl BundledFontCollection {
    pub(crate) fn create(factory: &IDWriteFactory5) -> Result<Self, WindowsError> {
        let base_factory: &IDWriteFactory = factory;
        let owner: IUnknown = factory.cast().map_err(|error| {
            WindowsError::new(error.code(), "Lotus could not retain its font data")
        })?;

        let loader = RegisteredFontLoader::create(factory)?;
        let builder = unsafe { factory.CreateFontSetBuilder() }.map_err(|error| {
            WindowsError::new(error.code(), "Lotus could not create its font set")
        })?;
        for face in font_faces() {
            let data_size = u32::try_from(face.len())
                .expect("bundled font faces are smaller than 4 GiB");
            let font_file = unsafe {
                loader.loader.CreateInMemoryFontFileReference(
                    base_factory,
                    face.as_ptr().cast(),
                    data_size,
                    &owner,
                )
            }
            .map_err(|error| {
                WindowsError::new(error.code(), "Lotus could not load its bundled font")
            })?;
            unsafe { builder.AddFontFile(&font_file) }.map_err(|error| {
                WindowsError::new(error.code(), "Lotus could not add its bundled font")
            })?;
        }
        let font_set = unsafe { builder.CreateFontSet() }.map_err(|error| {
            WindowsError::new(error.code(), "Lotus could not finalize its font set")
        })?;
        let collection = unsafe { factory.CreateFontCollectionFromFontSet(&font_set) }
            .map_err(|error| {
                WindowsError::new(
                    error.code(),
                    "Lotus could not create its font collection",
                )
            })?;

        Ok(Self {
            collection,
            _loader: loader,
        })
    }

    pub(crate) fn collection(&self) -> &IDWriteFontCollection1 {
        &self.collection
    }
}
