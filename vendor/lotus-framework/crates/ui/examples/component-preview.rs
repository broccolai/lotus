//! Render the standard controls with the same Iced widgets used by applications.

mod component_preview;

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    component_preview::export::run()
}

#[cfg(target_arch = "wasm32")]
fn main() {}
