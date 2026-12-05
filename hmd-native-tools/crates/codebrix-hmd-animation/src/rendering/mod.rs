//! Drawing on the GPU: the calibration of a drawing into its texture, the frame's
//! [`VectorScene`], the [`OffscreenRenderer`] (THE way this crate draws: into a texture of a
//! chosen size - a panel's picture in the world), the [`PictureTarget`] a drawing can be
//! rendered into for other drawing to read, and the [`DebugOverlay`].
//!
//! The browser version of this renderer also drew as a layer of a page's canvas (with the
//! page's frame loop, its canvas sizing and its compositing); a headset has no page, so the
//! texture path is the only one here.

mod canvas_calibration;
pub(crate) mod core;
pub(crate) mod coverage_collector;
mod cpu_clock;
mod debug_overlay;
mod offscreen_renderer;
pub(crate) mod picture_target;
pub(crate) mod scene_look;
pub(crate) mod hard_edge_rasterizer;
mod text_backdrop;
mod vector_scene;
mod vector_scene_text;

pub use canvas_calibration::CanvasCalibration;
pub use core::RenderStats;
pub use debug_overlay::{DebugOverlay, DebugOverlayCorner};
pub use offscreen_renderer::OffscreenRenderer;
pub use picture_target::PictureTarget;
pub use text_backdrop::TextBackdrop;
pub use vector_scene::VectorScene;
pub use vector_scene_text::CoverageRun;
pub(crate) use vector_scene::WaterDraw;
pub(crate) use vector_scene::PreRender;
pub(crate) use vector_scene::Hasher as GeometryKey;
#[cfg(test)]
pub(crate) use vector_scene::Item as SceneItem;
#[cfg(test)]
pub(crate) use self::core::TestBuilder;
#[cfg(test)]
pub(crate) use self::core::TestStrokeSource;
#[cfg(test)]
pub(crate) use self::core::{TestCompositeMode, TestOp, TestWaterBinding};
pub(crate) use core::srgb_to_linear as core_paint_srgb_to_linear;
pub(crate) use self::core::FxPassData as core_fx_pass_data;

/// The CPU clock of measurements, milliseconds (see cpu_clock.rs): for the retained drawing's
/// recording time in its [`RenderStats`].
pub(crate) fn cpu_clock_ms() -> f64 {
    cpu_clock::now_ms()
}
