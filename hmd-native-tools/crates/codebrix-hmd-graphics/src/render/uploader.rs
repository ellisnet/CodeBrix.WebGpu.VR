//! [`ModelUploader`]: making a model's GPU data on a loading thread, paced, so that a large
//! model (a temple: 30 MB of geometry, 256 MiB of textures) reaches the GPU while the render
//! thread keeps drawing at full rate; the render thread then only adds it (which costs well under
//! a millisecond). The scene's loading thread ([`crate::Scene::load_model`]) uses it.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use super::gpu::{GpuModel, GpuTexture, PipelineKey, upload_texture};
use super::models::{ModelBuilder, ModelInfo};
use crate::data::ModelData;

/// How fast the scene's loading thread ([`Scene::load_model`](crate::Scene::load_model)) uploads textures: after each `bytes_per_step` it hands what
/// it wrote to the GPU (an empty submit, so the copies do not all land in one frame's work)
/// and waits `pause`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UploadPace {
    /// Texture bytes per step.
    pub bytes_per_step: u64,
    /// The wait after each step.
    pub pause: Duration,
}

impl Default for UploadPace {
    /// 8 MiB every 40 ms (about 200 MiB a second): the copies cost the GPU a fraction of a
    /// millisecond now and then.
    fn default() -> UploadPace {
        UploadPace { bytes_per_step: 8 << 20, pause: Duration::from_millis(40) }
    }
}

/// Makes models' GPU data on any thread (it can be cloned and sent to a loading thread).
/// Textures are shared within one upload, not with the renderer's other models.
#[derive(Clone)]
pub(crate) struct ModelUploader {
    pub(crate) builder: ModelBuilder,
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    /// Also make the one-pass (multiview) twins of the pipelines (the scene's multiview setting
    /// is not Off), so that the first one-pass frame makes none on the render thread.
    pub(crate) multiview: Arc<std::sync::atomic::AtomicBool>,
}

/// A model whose GPU data is made, ready to be added on the render thread.
pub(crate) struct PreparedModel {
    pub(crate) model: GpuModel,
    pub(crate) info: ModelInfo,
    pub(crate) pipelines: Vec<(PipelineKey, wgpu::RenderPipeline)>,
}


impl ModelUploader {
    /// Makes `data`'s geometry, textures, materials and pipelines, pacing the texture uploads
    /// by `pace` (None: as fast as possible). Blocks for as long as that takes: call it on a
    /// loading thread.
    pub(crate) fn upload(&self, data: &ModelData, pace: Option<UploadPace>) -> PreparedModel {
        let mut cache: HashMap<String, Arc<GpuTexture>> = HashMap::new();
        let mut since_pause = 0u64;
        let (device, queue) = (&self.device, &self.queue);
        let mut texture = |t: &Arc<crate::data::TextureData>| -> Arc<GpuTexture> {
            let key = format!("{:?}|{}|{}x{}|{:p}", t.address, t.srgb, t.base.width, t.base.height, if t.address.is_some() { std::ptr::null() } else { Arc::as_ptr(t) });
            if let Some(found) = cache.get(&key) {
                return found.clone();
            }
            let made = Arc::new(upload_texture(device, queue, t));
            since_pause += made.bytes;
            if let Some(p) = pace
                && since_pause >= p.bytes_per_step
            {
                queue.submit([]);
                std::thread::sleep(p.pause);
                since_pause = 0;
            }
            cache.insert(key, made.clone());
            made
        };
        let (model, info, keys) = self.builder.build(data, &mut texture);
        // The geometry and the last textures go to the GPU now, not with a frame.
        queue.submit([]);
        let twins = self.multiview.load(std::sync::atomic::Ordering::Relaxed);
        let mut pipelines: Vec<(PipelineKey, wgpu::RenderPipeline)> = Vec::with_capacity(keys.len() * if twins { 2 } else { 1 });
        for k in keys {
            pipelines.push((k, self.builder.factory.create(device, k)));
            if twins {
                let twin = PipelineKey { multiview: true, ..k };
                pipelines.push((twin, self.builder.factory.create(device, twin)));
            }
        }
        PreparedModel { model, info, pipelines }
    }
}
