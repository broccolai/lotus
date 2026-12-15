use lotus_framework_core::typography::font_faces;
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteFactory5, IDWriteFontCollection1, IDWriteInMemoryFontFileLoader,
};
use windows::core::{Error as WindowsError, IUnknown, Interface};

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
