use lotus_ui::embedded_icon::EmbeddedIcon;
use lotus_ui::presentation::Presentation;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::DirectComposition::{
    IDCompositionEffectGroup, IDCompositionScaleTransform,
};
use windows::core::Error as WindowsError;

use super::composition_surface::{CompositionSurfaceCore, RecoverableSurface};
use super::device::{DeviceLost, DeviceRecovery, GraphicsDevice};
use super::presentation_renderer::{PresentationRenderer, PresentationRendererError};
use super::surface::{FrameResult, SurfaceError, SurfaceSize};
use crate::WindowHandle;

pub struct LauncherCompositionSurface {
    core: CompositionSurfaceCore,
    renderer: PresentationRenderer,
    scale: IDCompositionScaleTransform,
    identity_size: Option<SurfaceSize>,
    effect: IDCompositionEffectGroup,
}

impl LauncherCompositionSurface {
    fn create(
        graphics: &GraphicsDevice,
        hwnd: HWND,
        size: SurfaceSize,
    ) -> Result<Self, SurfaceError> {
        let core = CompositionSurfaceCore::create(graphics, hwnd, size)?;
        let scale = unsafe { core.composition_device().CreateScaleTransform()? };
        let effect = unsafe { core.composition_device().CreateEffectGroup()? };
        unsafe {
            core.visual().SetTransform(&scale)?;
            core.visual().SetEffect(&effect)?;
        }
        core.commit()?;
        let renderer = PresentationRenderer::create(graphics, core.swap_chain())?;
        Ok(Self {
            core,
            renderer,
            scale,
            identity_size: None,
            effect,
        })
    }

    fn resize(&mut self, size: SurfaceSize) -> Result<(), WindowsError> {
        self.core.resize(&mut self.renderer, size)
    }

    fn render(
        &mut self,
        presentation: &Presentation<EmbeddedIcon>,
        scale: f32,
        opacity: f32,
        needs_animation: bool,
    ) -> Result<FrameResult, PresentationRendererError> {
        let size = self.core.size();
        let center_x = as_f32(size.width()) * 0.5;
        let center_y = as_f32(size.height()) * 0.08;
        let identity = scale.to_bits() == 1.0_f32.to_bits();
        // Reapply the pivot on resize and whenever returning from a non-unit scale.
        // Invalidate before any fallible write so a partial update is retried.
        if !identity || self.identity_size != Some(size) {
            self.identity_size = None;
            unsafe {
                self.scale.SetCenterX2(center_x)?;
                self.scale.SetCenterY2(center_y)?;
                self.scale.SetScaleX2(scale)?;
                self.scale.SetScaleY2(scale)?;
            }
        }
        unsafe { self.effect.SetOpacity2(opacity)? };
        self.core.commit()?;
        self.identity_size = identity.then_some(size);

        let frame = self
            .core
            .render(&mut self.renderer, presentation, needs_animation)?;
        if matches!(frame, FrameResult::Presented { .. }) {
            // DirectWrite already uses physical pixels. Apply only the visual's
            // opening transform, using the same pivot as DirectComposition.
            let client = |rect| client_rect(rect, center_x, center_y, scale);
            crate::window::update_search_ime(
                self.core.hwnd(),
                self.renderer
                    .edit_geometry
                    .map(|(caret, field)| (client(caret), client(field))),
            );
        }
        Ok(frame)
    }
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "round client pixels for IMM"
)]
fn client_rect(rect: D2D_RECT_F, center_x: f32, center_y: f32, scale: f32) -> RECT {
    let pixel =
        |value: f32, center: f32| (center + (value - center) * scale).round() as i32;
    RECT {
        left: pixel(rect.left, center_x),
        top: pixel(rect.top, center_y),
        right: pixel(rect.right, center_x),
        bottom: pixel(rect.bottom, center_y),
    }
}

#[allow(
    clippy::cast_precision_loss,
    reason = "surface dimensions stay below f32 exact range"
)]
const fn as_f32(value: u32) -> f32 {
    value as f32
}

pub struct LauncherCompositionSurfaceState(RecoverableSurface<LauncherCompositionSurface>);

impl LauncherCompositionSurfaceState {
    pub fn size(&self) -> SurfaceSize {
        self.0.target(|surface| &surface.core).1
    }

    pub fn create(
        graphics: &GraphicsDevice,
        window: WindowHandle,
        size: SurfaceSize,
    ) -> Result<Self, SurfaceError> {
        let hwnd = window.raw();
        LauncherCompositionSurface::create(graphics, hwnd, size)
            .map(|surface| Self(RecoverableSurface::ready(surface)))
    }

    pub fn resize(&mut self, size: SurfaceSize) -> Result<(), SurfaceError> {
        if self.0.remember_resize(size) {
            return Ok(());
        }
        let surface = self.0.get_mut().expect("surface is ready");
        let hwnd = surface.core.hwnd();
        if let Err(error) = surface.resize(size) {
            return self.0.fail(hwnd, size, error);
        }
        Ok(())
    }

    pub fn render_scene(
        &mut self,
        presentation: &Presentation<EmbeddedIcon>,
        scale: f32,
        opacity: f32,
        needs_animation: bool,
    ) -> Result<FrameResult, SurfaceError> {
        let Some(surface) = self.0.get_mut() else {
            return Err(SurfaceError::DeviceLost(
                self.loss().expect("launcher surface is known to be lost"),
            ));
        };
        let hwnd = surface.core.hwnd();
        let size = surface.core.size();
        match surface.render(presentation, scale, opacity, needs_animation) {
            Ok(frame) => Ok(frame),
            Err(PresentationRendererError::Windows(error)) => {
                self.0.fail(hwnd, size, error)
            }
            Err(error) => Err(error.into()),
        }
    }

    pub fn recover(&mut self, recovery: &DeviceRecovery<'_>) -> Result<(), SurfaceError> {
        self.0.recover(
            recovery,
            |surface| &surface.core,
            LauncherCompositionSurface::create,
        )
    }

    pub const fn loss(&self) -> Option<DeviceLost> {
        self.0.loss()
    }
}
