//! Animated textures: a list of RGBA frames with per-frame durations (C#: `AnimatedTexture`), shown
//! as an ordinary scene texture whose picture follows the scene time - so a material, a ground, a
//! particle system or a sprite canvas that names its [`crate::TextureId`] shows the animation
//! without knowing it is one.
//!
//! STORAGE (decided here, C#'s `ChooseStorage` rule; the browser's `Storage`, `MaxArrayBytes` and
//! `StreamingSlots` options are dropped): every frame is uploaded ONCE into its own layer of a
//! texture array, and the frame shown is copied on the GPU into the texture the scene binds when
//! the frame changes (one texture-to-texture copy, recorded with the frame's work before the eye
//! passes). An animation larger than the device's array-layer limit or than
//! [`AnimatedTextureOptions::MAX_ARRAY_BYTES`] is STREAMED instead: its frames stay in memory and
//! the frame shown is written into the bound texture when it changes (no mipmaps then).
//!
//! WHAT DIFFERS FROM THE BROWSER VERSION, and why: the frame is picked from the scene time since
//! the texture was made (or restarted), not from a time the caller passes - the native side owns
//! time; the browser's per-frame 2D views of array layers are replaced by the one bound texture
//! (a layer view cannot be bound where a material expects its texture without changing every
//! shader); mipmaps are made on the CPU (as every texture of this crate) instead of by a GPU pass.

use crate::animation::AnimationLoopMode;
use crate::data::MipLevel;
use crate::data::mips::mip_chain;
use crate::error::GraphicsError;
use crate::render::gpu::GpuTexture;

/// 100-nanosecond ticks per second (C#'s `TimeSpan` resolution, kept so the frame arithmetic is
/// C#'s).
const TICKS_PER_SECOND: f64 = 10_000_000.0;

/// The settings of an animated texture (C#: `AnimatedTextureOptions`, with C#'s defaults). Times
/// are SECONDS (C#: `TimeSpan`).
#[derive(Clone, Debug, PartialEq)]
pub struct AnimatedTextureOptions {
    /// How playback continues after the last frame (C#: `LoopMode`; default Loop).
    pub loop_mode: AnimationLoopMode,
    /// True for sRGB frames, false for linear data (C#: `ColorSpace`; default sRGB).
    pub srgb: bool,
    /// True for a mip chain on every frame (C#: `Mipmaps`; array storage only).
    pub mipmaps: bool,
    /// True to premultiply colour by alpha once, while loading (C#: `PremultiplyAlpha`).
    pub premultiply_alpha: bool,
    /// The duration of every frame when `frame_durations` is empty, in seconds (C#:
    /// `DefaultFrameDuration`; default 0.1).
    pub default_frame_duration: f64,
    /// Per-frame durations in seconds (C#: `FrameDurations`); a shorter list repeats its last
    /// value.
    pub frame_durations: Vec<f64>,
    /// A label (C#: `Label`).
    pub label: Option<String>,
}

impl AnimatedTextureOptions {
    /// The largest texture array in bytes (mip chains included) before the frames are streamed
    /// instead (C#'s `DefaultMaxArrayBytes`: 256 MiB).
    pub const MAX_ARRAY_BYTES: u64 = 256 * 1024 * 1024;
}

impl Default for AnimatedTextureOptions {
    fn default() -> AnimatedTextureOptions {
        AnimatedTextureOptions { loop_mode: AnimationLoopMode::Loop, srgb: true, mipmaps: false, premultiply_alpha: false, default_frame_duration: 0.1, frame_durations: Vec::new(), label: None }
    }
}

/// What an animated texture is (C#: `FrameCount`, `Width`, `Height`, `LoopMode`,
/// `TotalDuration`), and which frame it shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnimatedTextureInfo {
    /// The number of frames.
    pub frame_count: usize,
    /// The width in pixels.
    pub width: u32,
    /// The height in pixels.
    pub height: u32,
    /// How playback continues after the last frame.
    pub loop_mode: AnimationLoopMode,
    /// The duration of one forward pass through every frame, in seconds.
    pub total_duration: f64,
    /// True when the frames are streamed (too large for one texture array) rather than all on
    /// the GPU.
    pub streamed: bool,
    /// The frame shown in the last frame drawn.
    pub frame_shown: usize,
}

/// Where the frames live.
enum Frames {
    /// One layer per frame (with their mip chains).
    Array(wgpu::Texture),
    /// The frames' pixels, written into the bound texture when shown.
    Streamed(Vec<Vec<u8>>),
}

/// One animated texture: its frames, timing and the frame it shows.
pub(crate) struct AnimatedTexture {
    pub(crate) width: u32,
    pub(crate) height: u32,
    mip_levels: u32,
    frames: Frames,
    timing: FrameTiming,
    pub(crate) loop_mode: AnimationLoopMode,
    /// The scene time playback started at (None: at the next frame).
    start: Option<f64>,
    /// The frame in the bound texture now, and the one the next frame work copies in.
    shown: Option<usize>,
    pending_copy: Option<usize>,
}

impl AnimatedTexture {
    /// The frames uploaded, and the texture the scene binds (frame 0 in it, written at once).
    pub(crate) fn new(device: &wgpu::Device, queue: &wgpu::Queue, max_layers: u32, width: u32, height: u32, frames: &[&[u8]], options: &AnimatedTextureOptions) -> Result<(AnimatedTexture, GpuTexture), GraphicsError> {
        if frames.is_empty() {
            return Err(GraphicsError::new("An animated texture needs at least one frame."));
        }
        if width == 0 || height == 0 || width > 8192 || height > 8192 {
            return Err(GraphicsError::new(format!("An animated texture is 1 to 8192 pixels on each side; {width} x {height} was asked for.")));
        }
        let frame_bytes = width as usize * height as usize * 4;
        for (index, frame) in frames.iter().enumerate() {
            if frame.len() != frame_bytes {
                return Err(GraphicsError::new(format!("Frame {index} of the animated texture has {} bytes; a {width} x {height} RGBA8 frame has {frame_bytes}.", frame.len())));
            }
        }
        let streamed = streams(max_layers, width, height, frames.len(), options.mipmaps);
        let label = options.label.clone().unwrap_or_else(|| "codebrix-hmd-graphics animated texture".to_string());
        let format = if options.srgb { wgpu::TextureFormat::Rgba8UnormSrgb } else { wgpu::TextureFormat::Rgba8Unorm };
        let prepared: Vec<Vec<u8>> = frames
            .iter()
            .map(|f| {
                let mut pixels = f.to_vec();
                if options.premultiply_alpha {
                    premultiply(&mut pixels);
                }
                pixels
            })
            .collect();
        let chains: Vec<Vec<MipLevel>> = prepared.iter().map(|p| {
            let base = MipLevel { width, height, pixels: p.clone() };
            if options.mipmaps && !streamed { mip_chain(&base, options.srgb, None) } else { vec![base] }
        }).collect();
        let mip_levels = chains[0].len() as u32;
        let make = |layers: u32, usage: wgpu::TextureUsages, label: &str| device.create_texture(&wgpu::TextureDescriptor { label: Some(label), size: wgpu::Extent3d { width, height, depth_or_array_layers: layers }, mip_level_count: mip_levels, sample_count: 1, dimension: wgpu::TextureDimension::D2, format, usage, view_formats: &[] });
        let write = |texture: &wgpu::Texture, layer: u32, chain: &[MipLevel]| {
            for (level, mip) in chain.iter().enumerate() {
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo { texture, mip_level: level as u32, origin: wgpu::Origin3d { x: 0, y: 0, z: layer }, aspect: wgpu::TextureAspect::All },
                    &mip.pixels,
                    wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(mip.width * 4), rows_per_image: Some(mip.height) },
                    wgpu::Extent3d { width: mip.width, height: mip.height, depth_or_array_layers: 1 },
                );
            }
        };
        let shown = make(1, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST, &label);
        write(&shown, 0, &chains[0]);
        let bytes_per_frame: u64 = chains[0].iter().map(|m| m.pixels.len() as u64).sum();
        let stored = if streamed {
            Frames::Streamed(prepared)
        } else {
            let array = make(frames.len() as u32, wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST, &format!("{label} frames"));
            for (layer, chain) in chains.iter().enumerate() {
                write(&array, layer as u32, chain);
            }
            Frames::Array(array)
        };
        let gpu = GpuTexture { view: shown.create_view(&wgpu::TextureViewDescriptor::default()), texture: shown, bytes: bytes_per_frame * if streamed { 1 } else { frames.len() as u64 + 1 } };
        let timing = FrameTiming::new(&durations(frames.len(), options));
        Ok((AnimatedTexture { width, height, mip_levels, frames: stored, timing, loop_mode: options.loop_mode, start: None, shown: Some(0), pending_copy: None }, gpu))
    }

    pub(crate) fn frame_count(&self) -> usize {
        self.timing.frame_ends.len()
    }

    pub(crate) fn total_duration(&self) -> f64 {
        self.timing.total() as f64 / TICKS_PER_SECOND
    }

    pub(crate) fn frame_duration(&self, frame: usize) -> Option<f64> {
        self.timing.durations.get(frame).map(|d| *d as f64 / TICKS_PER_SECOND)
    }

    /// The frame shown after `elapsed` seconds of playback (C#: `GetFrameIndex`).
    pub(crate) fn frame_index(&self, elapsed: f64) -> usize {
        self.timing.frame_index(seconds_to_ticks(elapsed), self.loop_mode)
    }

    pub(crate) fn restart(&mut self) {
        self.start = None;
    }

    pub(crate) fn info(&self) -> AnimatedTextureInfo {
        AnimatedTextureInfo { frame_count: self.frame_count(), width: self.width, height: self.height, loop_mode: self.loop_mode, total_duration: self.total_duration(), streamed: matches!(self.frames, Frames::Streamed(_)), frame_shown: self.shown.unwrap_or(0) }
    }

    /// The frame's choice: the frame the scene time asks for; a streamed frame is written into
    /// the bound texture now, an array frame's copy waits for the frame work.
    pub(crate) fn prepare(&mut self, queue: &wgpu::Queue, scene_time: f64, bound: &wgpu::Texture) {
        let start = *self.start.get_or_insert(scene_time);
        let frame = self.frame_index(scene_time - start);
        if self.shown == Some(frame) {
            return;
        }
        match &self.frames {
            Frames::Array(_) => self.pending_copy = Some(frame),
            Frames::Streamed(pixels) => {
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo { texture: bound, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                    &pixels[frame],
                    wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(self.width * 4), rows_per_image: Some(self.height) },
                    wgpu::Extent3d { width: self.width, height: self.height, depth_or_array_layers: 1 },
                );
            }
        }
        self.shown = Some(frame);
    }

    pub(crate) fn has_work(&self) -> bool {
        self.pending_copy.is_some()
    }

    /// Records the copy of the frame shown (every mip level) into the bound texture.
    pub(crate) fn record(&mut self, encoder: &mut wgpu::CommandEncoder, bound: &wgpu::Texture) {
        let (Some(frame), Frames::Array(array)) = (self.pending_copy.take(), &self.frames) else {
            return;
        };
        for level in 0..self.mip_levels {
            let (w, h) = ((self.width >> level).max(1), (self.height >> level).max(1));
            encoder.copy_texture_to_texture(
                wgpu::TexelCopyTextureInfo { texture: array, mip_level: level, origin: wgpu::Origin3d { x: 0, y: 0, z: frame as u32 }, aspect: wgpu::TextureAspect::All },
                wgpu::TexelCopyTextureInfo { texture: bound, mip_level: level, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
        }
    }
}

/// True when the frames are streamed: more frames than the device's array layers, or more bytes
/// than [`AnimatedTextureOptions::MAX_ARRAY_BYTES`] (C#'s `ChooseStorage`).
pub(crate) fn streams(max_layers: u32, width: u32, height: u32, count: usize, mipmaps: bool) -> bool {
    if max_layers != 0 && count as u64 > u64::from(max_layers) {
        return true;
    }
    let bytes = f64::from(width) * f64::from(height) * 4.0 * count as f64 * if mipmaps { 4.0 / 3.0 } else { 1.0 };
    bytes > AnimatedTextureOptions::MAX_ARRAY_BYTES as f64
}

/// The frame timing of an animation: durations and running end times in 100 ns ticks (C#'s).
pub(crate) struct FrameTiming {
    durations: Vec<i64>,
    frame_ends: Vec<i64>,
}

impl FrameTiming {
    pub(crate) fn new(durations_in_seconds: &[f64]) -> FrameTiming {
        let durations: Vec<i64> = durations_in_seconds.iter().map(|seconds| seconds_to_ticks(*seconds).max(1)).collect();
        let mut total = 0;
        let frame_ends = durations
            .iter()
            .map(|duration| {
                total += duration;
                total
            })
            .collect();
        FrameTiming { durations, frame_ends }
    }

    fn total(&self) -> i64 {
        *self.frame_ends.last().unwrap_or(&0)
    }

    /// C#'s `GetFrameIndex` on ticks.
    pub(crate) fn frame_index(&self, elapsed: i64, loop_mode: AnimationLoopMode) -> usize {
        let total = self.total();
        let last = self.frame_ends.len().saturating_sub(1);
        if last == 0 || total <= 0 {
            return 0;
        }
        let time = elapsed.max(0);
        match loop_mode {
            AnimationLoopMode::Once => {
                if time >= total {
                    last
                } else {
                    self.find(time)
                }
            }
            AnimationLoopMode::PingPong => {
                let back = total - self.durations[0] - self.durations[last];
                if back <= 0 {
                    return self.find(time % total);
                }
                let position = time % (total + back);
                if position < total { self.find(position) } else { self.find(self.frame_ends[last - 1] - 1 - (position - total)) }
            }
            AnimationLoopMode::Loop => self.find(time % total),
        }
    }

    /// The first frame whose end is after `time` (C#'s binary search).
    fn find(&self, time: i64) -> usize {
        let (mut low, mut high) = (0usize, self.frame_ends.len() - 1);
        while low < high {
            let middle = (low + high) >> 1;
            if self.frame_ends[middle] > time {
                high = middle;
            } else {
                low = middle + 1;
            }
        }
        low
    }
}

/// Seconds as 100 ns ticks, rounded.
fn seconds_to_ticks(seconds: f64) -> i64 {
    if seconds.is_finite() { (seconds * TICKS_PER_SECOND).round() as i64 } else { 0 }
}

/// The per-frame durations in seconds (C#'s `ReadDurations` for a source without timing):
/// `frame_durations` (its last value repeated), else the default; a duration that is not positive
/// becomes the default (or 0.1 s when the default is not positive either).
pub(crate) fn durations(count: usize, options: &AnimatedTextureOptions) -> Vec<f64> {
    let fallback = if options.default_frame_duration > 0.0 { options.default_frame_duration } else { 0.1 };
    (0..count)
        .map(|index| {
            let duration = if options.frame_durations.is_empty() { fallback } else { options.frame_durations[index.min(options.frame_durations.len() - 1)] };
            if duration > 0.0 { duration } else { fallback }
        })
        .collect()
}

/// C#'s `ImageUpload.Premultiply`: colour times alpha, rounded, for every pixel that is not
/// opaque.
pub(crate) fn premultiply(rgba: &mut [u8]) {
    for pixel in rgba.chunks_exact_mut(4) {
        let alpha = u32::from(pixel[3]);
        if alpha == 255 {
            continue;
        }
        for channel in &mut pixel[0..3] {
            *channel = ((u32::from(*channel) * alpha + 127) / 255) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{AnimatedTextureOptions, FrameTiming, durations, premultiply, streams};
    use crate::animation::AnimationLoopMode;

    const MS: i64 = 10_000;

    fn timing(milliseconds: &[f64]) -> FrameTiming {
        FrameTiming::new(&milliseconds.iter().map(|m| m / 1000.0).collect::<Vec<_>>())
    }

    #[test]
    fn loop_wraps_at_the_total_duration() {
        let t = timing(&[100.0, 100.0, 100.0]);
        assert_eq!(t.frame_index(0, AnimationLoopMode::Loop), 0);
        assert_eq!(t.frame_index(99 * MS, AnimationLoopMode::Loop), 0);
        assert_eq!(t.frame_index(100 * MS, AnimationLoopMode::Loop), 1);
        assert_eq!(t.frame_index(299 * MS, AnimationLoopMode::Loop), 2);
        assert_eq!(t.frame_index(300 * MS, AnimationLoopMode::Loop), 0);
        assert_eq!(t.frame_index(-5 * MS, AnimationLoopMode::Loop), 0);
    }

    #[test]
    fn once_holds_the_last_frame() {
        let t = timing(&[100.0, 100.0, 100.0]);
        assert_eq!(t.frame_index(250 * MS, AnimationLoopMode::Once), 2);
        assert_eq!(t.frame_index(10_000 * MS, AnimationLoopMode::Once), 2);
    }

    #[test]
    fn ping_pong_does_not_repeat_the_end_frames() {
        let t = timing(&[100.0, 100.0, 100.0, 100.0]);
        let frames: Vec<usize> = (0..12).map(|step| t.frame_index(step * 100 * MS + MS, AnimationLoopMode::PingPong)).collect();
        assert_eq!(frames, vec![0, 1, 2, 3, 2, 1, 0, 1, 2, 3, 2, 1]);
        let two = timing(&[100.0, 100.0]);
        assert_eq!(two.frame_index(150 * MS, AnimationLoopMode::PingPong), 1);
        assert_eq!(two.frame_index(250 * MS, AnimationLoopMode::PingPong), 0);
    }

    #[test]
    fn uneven_durations_are_honoured() {
        let t = timing(&[50.0, 200.0, 10.0]);
        assert_eq!(t.frame_index(49 * MS, AnimationLoopMode::Loop), 0);
        assert_eq!(t.frame_index(50 * MS, AnimationLoopMode::Loop), 1);
        assert_eq!(t.frame_index(255 * MS, AnimationLoopMode::Loop), 2);
        assert_eq!(timing(&[100.0]).frame_index(12345 * MS, AnimationLoopMode::PingPong), 0);
    }

    #[test]
    fn durations_repeat_the_last_value_and_replace_bad_ones() {
        let mut options = AnimatedTextureOptions::default();
        assert_eq!(durations(2, &options), vec![0.1, 0.1]);
        options.frame_durations = vec![0.05, 0.2];
        assert_eq!(durations(4, &options), vec![0.05, 0.2, 0.2, 0.2]);
        options.frame_durations = vec![0.0, -1.0];
        options.default_frame_duration = 0.25;
        assert_eq!(durations(2, &options), vec![0.25, 0.25]);
        options.default_frame_duration = 0.0;
        assert_eq!(durations(1, &options), vec![0.1]);
    }

    #[test]
    fn frames_stream_above_the_budget_or_the_layer_limit() {
        assert!(!streams(256, 64, 64, 8, false));
        assert!(streams(4, 64, 64, 8, false));
        assert!(!streams(2048, 1024, 1024, 64, false), "exactly 256 MiB stays in an array");
        assert!(streams(2048, 1024, 1024, 64, true), "with mipmaps it is over the budget");
    }

    #[test]
    fn premultiply_rounds_as_csharp() {
        let mut pixels = [255, 128, 0, 128, 10, 20, 30, 255, 200, 200, 200, 0];
        premultiply(&mut pixels);
        assert_eq!(pixels, [128, 64, 0, 128, 10, 20, 30, 255, 0, 0, 0, 0]);
    }

    #[test]
    fn the_defaults_are_the_csharp_defaults() {
        let options = AnimatedTextureOptions::default();
        assert_eq!(options.loop_mode, AnimationLoopMode::Loop);
        assert!(options.srgb && !options.mipmaps && !options.premultiply_alpha);
        assert_eq!(options.default_frame_duration, 0.1);
        assert_eq!(AnimatedTextureOptions::MAX_ARRAY_BYTES, 256 * 1024 * 1024);
    }
}
