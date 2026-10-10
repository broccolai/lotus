use std::path::{Path, PathBuf};

pub use lotus_assets::{
    CustomImageError, MascotAnimation, MascotFrame, MascotImage, MascotLoopCount,
    import_application_icon, import_custom_image, load_custom_image, load_mascot_image,
};
use lotus_ui::icon::RasterIcon;

use crate::resource_cache::BoundedResourceCache;
use crate::responsiveness::{CacheClass, METRICS};

const CUSTOM_IMAGE_CACHE_BYTES: usize = 4 * 1024 * 1024;

pub struct CustomImageCache {
    images: BoundedResourceCache<PathBuf, RasterIcon>,
}

impl Default for CustomImageCache {
    fn default() -> Self {
        Self {
            images: BoundedResourceCache::new(
                CacheClass::CustomImages,
                CUSTOM_IMAGE_CACHE_BYTES,
            ),
        }
    }
}

impl CustomImageCache {
    pub fn image(&mut self, path: &Path) -> Result<RasterIcon, CustomImageError> {
        if let Some(image) = self.images.get(path) {
            return Ok(image.clone());
        }

        let decode_started = std::time::Instant::now();
        let image = load_custom_image(path);
        METRICS.record_icon_raster(decode_started.elapsed());
        let image = image?;
        let _ = self
            .images
            .insert(path.to_path_buf(), image.clone(), image.pixels().len());
        Ok(image)
    }

    pub fn clear(&mut self) {
        self.images.clear();
    }
}
