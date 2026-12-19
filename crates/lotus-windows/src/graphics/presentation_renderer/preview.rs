//! Render a Lotus presentation into a private bitmap, without an HWND or swap chain.
use image::ImageEncoder;
use lotus_ui::embedded_icon::EmbeddedIcon;
use lotus_ui::presentation::Presentation;
use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_CPU_READ, D2D1_MAP_OPTIONS_READ,
};

use super::{
    GraphicsDevice, PresentationDrawResult, PresentationRenderer, target_bitmap_properties,
};
use crate::graphics::{SurfaceError, SurfaceSize};

pub struct PreviewRenderer(PresentationRenderer);

impl PreviewRenderer {
    pub fn new(graphics: &GraphicsDevice) -> Result<Self, SurfaceError> {
        Ok(Self(PresentationRenderer::new(graphics)?))
    }

    pub fn png(
        &mut self,
        size: SurfaceSize,
        presentation: &Presentation<EmbeddedIcon>,
    ) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let extent = D2D_SIZE_U {
            width: size.width(),
            height: size.height(),
        };
        let mut properties = target_bitmap_properties();
        let renderer = &mut self.0;
        // Both bitmaps and the drawing context live on this worker's D2D device.
        let target = unsafe {
            renderer
                .context
                .CreateBitmap(extent, None, 0, &raw const properties)?
        };
        unsafe { renderer.context.SetTarget(&target) };
        renderer.target = Some(target.clone());
        let result = renderer.draw(presentation);
        renderer.detach_target();
        if matches!(result?, PresentationDrawResult::RecreateTarget) {
            return Err("preview target lost".into());
        }
        properties.bitmapOptions =
            D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW;
        let readback = unsafe {
            let bitmap =
                renderer
                    .context
                    .CreateBitmap(extent, None, 0, &raw const properties)?;
            bitmap.CopyFromBitmap(None, &target, None)?;
            bitmap
        };
        let stride = usize::try_from(extent.width)? * 4;
        let mut pixels = vec![0; stride * extent.height as usize];
        // Map exposes padded BGRA rows until Unmap. Copy only the active bytes.
        unsafe {
            let mapped = readback.Map(D2D1_MAP_OPTIONS_READ)?;
            for (y, row) in pixels.chunks_exact_mut(stride).enumerate() {
                let start = mapped.bits.add(y * mapped.pitch as usize);
                row.copy_from_slice(std::slice::from_raw_parts(start, stride));
            }
            readback.Unmap()?;
        }
        for pixel in pixels.chunks_exact_mut(4) {
            pixel.swap(0, 2);
            let alpha = u16::from(pixel[3]);
            if alpha > 0 && alpha < 255 {
                for channel in &mut pixel[..3] {
                    let straight = (u16::from(*channel) * 255 + alpha / 2) / alpha;
                    *channel = u8::try_from(straight).unwrap_or(255);
                }
            }
        }
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png).write_image(
            &pixels,
            extent.width,
            extent.height,
            image::ExtendedColorType::Rgba8,
        )?;
        Ok(png)
    }
}
