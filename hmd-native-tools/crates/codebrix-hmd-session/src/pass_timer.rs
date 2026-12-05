//! The GPU time of each STAGE of a session's frame (the statistics block's `pass_ms`), measured by
//! `codebrix_hmd_gpu::PassTimer` from timestamp marks: the session marks the work before the eyes
//! (shadow maps, particle and wave steps, sprite canvases, animated textures), each eye's pass and
//! the end of its own encoder; the scene marks the water's capture, the HDR tone pass with bloom
//! and the panels drawn after its own passes; the runtime marks its interface pass (controllers,
//! plate, menu, fade, loading display). The display times its lens correction itself and the 2D
//! drawings their redraws with a timestamp pair of their own; the session adds those two.
//!
//! WITH BOTH EYES IN ONE PASS (multiview) the eyes are one figure: `pass_ms[0]` is both eyes and
//! `pass_ms[1]` is 0, flagged in `pass_flags` (bit 1). One pass cannot be split by eye: the GPU
//! draws both views of each draw together.
//!
//! The times come back a few frames after their frame (`pass_frame`) and are never waited for.
//! Without timestamps (a headless session opened without GPU timing) nothing is measured
//! (`pass_flags` bit 0 clear).
//!
//! ONLY SOME FRAMES ARE TIMED (CHOSEN): one in [`LIVE_INTERVAL`] on the headset (once a second at
//! 90 Hz) and one in [`HEADLESS_INTERVAL`] headless. Each mark is an empty render pass on a 1 x 1
//! target that writes a timestamp, and marks cost GPU time: OBSERVED on the headset with an Intel
//! integrated GPU (the forest sample, seed 7, 30 s at the render scale's floor), marks on every
//! frame raised the eye passes' GPU time from 4.78 to 5.04 ms, and the run missed 190 refreshes
//! with the world shown against 28 without them (a weak figure on its own: runs of one build
//! missed between 28 and 226 there, GPU-bound at the floor). INFERRED, not confirmed: each pass
//! boundary with a timestamp makes that GPU finish the work before it. On one frame a second the
//! cost is that frame's only.

use std::sync::Arc;

use codebrix_hmd_gpu::{PassTimer, PassTimes};

/// A live session times one frame in this many (once a second at 90 Hz).
pub const LIVE_INTERVAL: u64 = 90;
/// A headless session times one frame in this many.
pub const HEADLESS_INTERVAL: u64 = 30;
use codebrix_hmd_runtime::{PassMarks, wgpu};

/// The runtime's marks of its interface pass, forwarded to the timer.
struct Marks(Arc<PassTimer>);

impl PassMarks for Marks {
    fn mark(&self, encoder: &mut wgpu::CommandEncoder, stage: u8) {
        self.0.mark(encoder, stage);
    }
}

/// The session's stage timer (see the [module documentation](self)).
pub struct SessionPassTimer {
    timer: Arc<PassTimer>,
    interval: u64,
    marks: Arc<dyn PassMarks>,
    device: wgpu::Device,
}

impl SessionPassTimer {
    /// A timer on the session's device (None when it cannot write timestamps).
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, headless: bool) -> Option<SessionPassTimer> {
        // CODEBRIX_HMD_PASS_TIMING=off: no stage marks (a maintainer's switch for measuring their
        // own cost).
        if std::env::var("CODEBRIX_HMD_PASS_TIMING").is_ok_and(|v| v == "off") {
            return None;
        }
        let timer = PassTimer::new(device, queue)?;
        Some(SessionPassTimer { marks: Arc::new(Marks(Arc::clone(&timer))), timer, interval: if headless { HEADLESS_INTERVAL } else { LIVE_INTERVAL }, device: device.clone() })
    }

    /// The timer (for the scene and the session's own marks).
    pub fn timer(&self) -> Arc<PassTimer> {
        Arc::clone(&self.timer)
    }

    /// Whether frame `frame` is timed.
    pub fn times(&self, frame: u64) -> bool {
        frame.is_multiple_of(self.interval)
    }

    /// The marks for the runtime's interface pass.
    pub fn marks(&self) -> Arc<dyn PassMarks> {
        Arc::clone(&self.marks)
    }

    /// After the frame's submit: reads back what the GPU has written; the newest frame's times.
    pub fn submitted(&self) -> Option<PassTimes> {
        self.timer.submitted(&self.device);
        self.timer.latest()
    }
}
