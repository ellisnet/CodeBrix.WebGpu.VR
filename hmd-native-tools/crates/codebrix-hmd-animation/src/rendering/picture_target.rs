//! `PictureTarget`: a picture of a fixed pixel size that the crate DRAWS each frame (another
//! session, drawn into it by [`OffscreenRenderer::render_picture`](crate::rendering::OffscreenRenderer::render_picture))
//! and other drawing READS in the same frame - strokes that pick their colours from it
//! ([`StrokeColorSource::Target`](crate::strokes::StrokeColorSource::Target)) or a picture element
//! that shows it ([`ImageShape::from_picture_target`](crate::shapes::ImageShape::from_picture_target)).
//! No C# equivalent.
//!
//! THE PICTURE is a GPU texture made at its first use: `Rgba8Unorm` holding PREMULTIPLIED
//! sRGB-ENCODED colour (the crate's convention for a premultiplied picture), cleared to
//! transparent and drawn again by each `render_picture`. Renders recorded into ONE command encoder
//! run in the order they were recorded, so a picture rendered BEFORE its readers in a frame gives
//! them this frame's picture; rendered after them it gives the previous frame's (and a transparent
//! one on the first frame) - a stroke pickup that reads a picture before it was drawn in the frame
//! is reported once through `DrawingSession::take_reports`. "The frame" is the number the caller
//! hands to [`OffscreenRenderer::begin_frame`](crate::rendering::OffscreenRenderer::begin_frame)
//! (0, the default, turns that check off).
//!
//! Crate-internal: the registry that finds a target by its stand-in picture's id (the renderer
//! draws an `ImageShape` of a target through the ordinary picture path, keyed by that id) and the
//! frame number published by `OffscreenRenderer::begin_frame` (one thread: the thread that
//! renders).

use std::cell::Cell;
use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, Weak};
use std::sync::Arc;

use codebrix_hmd_gpu::wgpu;
use peniko::{ImageAlphaType, ImageData, ImageFormat};

/// The format of a picture target's texture: premultiplied sRGB-encoded bytes.
pub(crate) const PICTURE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// A picture the crate draws each frame and other drawing reads (no C# equivalent). Clones are
/// the SAME picture (equality is identity). Its GPU texture is made at its first use on the
/// renderer's device. `Send + Sync` (unlike the browser version, whose page had one thread): a
/// description that names a target can be made on any thread.
#[derive(Clone)]
pub struct PictureTarget {
    inner: Arc<Inner>,
}

struct Inner {
    size: (u32, u32),
    /// The picture's stand-in for the picture path: no pixels (4 bytes), the target's size; its
    /// blob id is the target's key in the registry.
    stand_in: ImageData,
    gpu: Mutex<Option<PictureTexture>>,
    /// The frame the picture was last drawn in (0: never).
    drawn_frame: AtomicU64,
}

/// A picture target's texture on one device.
#[derive(Clone)]
pub(crate) struct PictureTexture {
    device: wgpu::Device,
    /// Kept with its view (the view keeps the texture alive; this keeps it visible to the code).
    #[allow(dead_code)]
    texture: wgpu::Texture,
    pub(crate) view: wgpu::TextureView,
}

/// The live targets by their stand-in's blob id: process-wide, because a target is made where a
/// description is made (any thread) and found where it is drawn (the render thread).
static TARGETS: Mutex<Option<HashMap<u64, Weak<Inner>>>> = Mutex::new(None);

fn targets() -> std::sync::MutexGuard<'static, Option<HashMap<u64, Weak<Inner>>>> {
    TARGETS.lock().unwrap_or_else(|e| e.into_inner())
}

thread_local! {
    static CANVAS_FRAME: Cell<u64> = const { Cell::new(0) };
}

impl Drop for Inner {
    fn drop(&mut self) {
        let id = self.stand_in.data.id();
        if let Some(map) = targets().as_mut() {
            map.remove(&id);
        }
    }
}

impl PictureTarget {
    /// The largest side a picture target may have (WebGPU's guaranteed texture size).
    pub const MAX_SIZE: u32 = 8192;

    /// A picture of `width` x `height` pixels. The error says what is wrong with the size.
    /// Recommended: half the drawing's texture or less for a colour source (pickup averages anyway); the
    /// picture costs the renderer's multisampled targets at its size plus the picture itself.
    pub fn new(width: u32, height: u32) -> Result<PictureTarget, String> {
        if width < 1 || height < 1 || width > Self::MAX_SIZE || height > Self::MAX_SIZE {
            return Err(format!("A picture target needs a width and a height of 1 to {} pixels (it was {width} x {height}).", Self::MAX_SIZE));
        }
        let stand_in = ImageData { data: peniko::Blob::new(Arc::new(vec![0u8; 4])), format: ImageFormat::Rgba8, alpha_type: ImageAlphaType::AlphaPremultiplied, width, height };
        let id = stand_in.data.id();
        let inner = Arc::new(Inner { size: (width, height), stand_in, gpu: Mutex::new(None), drawn_frame: AtomicU64::new(0) });
        targets().get_or_insert_with(HashMap::new).insert(id, Arc::downgrade(&inner));
        Ok(PictureTarget { inner })
    }

    /// The size in pixels.
    pub fn size(&self) -> (u32, u32) {
        self.inner.size
    }

    /// The target's identity (the same for clones).
    pub(crate) fn id(&self) -> u64 {
        self.inner.stand_in.data.id()
    }

    /// The stand-in the picture path draws a target with (its id finds the target again).
    pub(crate) fn stand_in(&self) -> &ImageData {
        &self.inner.stand_in
    }

    /// The target whose stand-in has this blob id.
    pub(crate) fn find(blob_id: u64) -> Option<PictureTarget> {
        targets().as_ref().and_then(|map| map.get(&blob_id)).and_then(Weak::upgrade).map(|inner| PictureTarget { inner })
    }

    /// The picture's texture on this device, made (transparent) at its first use or when the
    /// device changed.
    pub(crate) fn texture(&self, device: &wgpu::Device) -> PictureTexture {
        let mut gpu = self.inner.gpu.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = gpu.as_ref() {
            if &t.device == device {
                return t.clone();
            }
        }
        let (width, height) = self.inner.size;
        let texture = device.create_texture(&wgpu::TextureDescriptor { label: Some("animation picture target"), size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: PICTURE_FORMAT, usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING, view_formats: &[] });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let made = PictureTexture { device: device.clone(), texture, view };
        *gpu = Some(made.clone());
        made
    }

    /// Records that the picture is drawn in this frame.
    pub(crate) fn mark_drawn(&self, frame: u64) {
        self.inner.drawn_frame.store(frame, Ordering::Relaxed);
    }

    /// The frame the picture was last drawn in (0: never).
    pub(crate) fn drawn_frame(&self) -> u64 {
        self.inner.drawn_frame.load(Ordering::Relaxed)
    }
}

impl PartialEq for PictureTarget {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }
}

impl fmt::Debug for PictureTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PictureTarget({} x {}, id {})", self.inner.size.0, self.inner.size.1, self.id())
    }
}

/// Publishes the frame being drawn (`OffscreenRenderer::begin_frame`).
pub(crate) fn set_canvas_frame(frame: u64) {
    CANVAS_FRAME.with(|c| c.set(frame));
}

/// The frame being drawn (0: no frame numbers given, the order is not checked).
pub(crate) fn canvas_frame() -> u64 {
    CANVAS_FRAME.with(|c| c.get())
}

/// True when a reader in frame `current` sees a picture drawn in frame `drawn` - that is, NOT
/// this frame's picture (it is rendered after the reader, or not at all this frame). False when
/// no frame numbers are given (`current` 0).
pub(crate) fn read_too_early(drawn: u64, current: u64) -> bool {
    current > 0 && drawn != current
}

/// The report for a picture read before it was drawn in the frame.
pub(crate) fn early_read_report(target: &PictureTarget) -> String {
    let (w, h) = target.size();
    format!("A stroke set picks its colours from a {w} x {h} picture target that was not drawn yet in this frame: render the picture (OffscreenRenderer::render_picture) BEFORE the drawings that read it in the frame (until then they see the previous frame's picture, and a transparent one on the first frame).")
}
