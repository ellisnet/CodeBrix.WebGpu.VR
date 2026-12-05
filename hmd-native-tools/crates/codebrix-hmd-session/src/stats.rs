//! The session's statistics block (`cbhmd_statistics_get`), kept by the frame loop and
//! read on demand. The models' and the water's figures come from the scene's published tables
//! (`crate::scene::Tables`), the 2D drawings' from [`crate::drawings::DrawingHost`], the per-stage
//! GPU times from [`crate::pass_timer`].

/// The statistics (see the [module documentation](self)). Times in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Statistics {
    /// Frames run.
    pub frames: u64,
    /// Late frames after the warm-up (live; headless: 0): the runtime's frame loop calls a frame
    /// late when the display's present interval before it was above 1.5 refresh periods, from the
    /// 91st frame on. A frame several refreshes late counts ONCE here (the runtime's own status
    /// and summary lines count the whole refresh periods missed instead).
    pub missed_frames: u64,
    /// Of them, those missed while the loading display was up ([`crate::loading`]): they do not
    /// show on its uniform field.
    pub missed_frames_loading: u64,
    /// The loading state's phase now ([`crate::loading::LoadingPhase`]).
    pub loading_phase: u32,
    /// GPU time of the eye passes (the scene and the application's panels, both eyes): the
    /// newest measurement, the mean and the largest of the last second (0 when not measured:
    /// a headless session measures only with `gpu_timing`).
    pub gpu_ms_last: f32,
    /// Mean of the last second.
    pub gpu_ms_mean: f32,
    /// Largest of the last second.
    pub gpu_ms_max: f32,
    /// The render scale now.
    pub render_scale: f32,
    /// The lowest render scale so far.
    pub render_scale_lowest: f32,
    /// CPU time applying commands in the last frame.
    pub cpu_apply_ms: f32,
    /// CPU time of the last frame's whole update (commands, locomotion, publishing).
    pub cpu_update_ms: f32,
    /// CPU time recording the last frame's rendering.
    pub cpu_record_ms: f32,
    /// GPU time per stage of the frame, milliseconds: 0 the left eye (or BOTH eyes when they were
    /// one pass: `pass_flags` bit 1), 1 the right eye, 2 the lens correction, 3 the frame's work
    /// before the eyes (shadow maps, particle and wave steps, sprite canvases, animated textures),
    /// 4 the panels and the 2D drawings (redraws, and the panels' own passes after the scene's),
    /// 5 the water's capture of the eye picture, 6 the HDR tone pass and bloom, 7 the runtime's
    /// interface (controllers, plate, menu, fade, loading display); 0 for a stage that did not run
    /// (or before the first measurement: `pass_flags` bit 0). See [`crate::pass_timer`].
    pub pass_ms: [f32; 8],
    /// Bit 0: `pass_ms` are measured; bit 1: the eyes were one pass (multiview), so `pass_ms[0]`
    /// is both eyes and `pass_ms[1]` is 0 (one pass cannot be split by eye).
    pub pass_flags: u32,
    /// The frame `pass_ms` belong to (they come back from the GPU a few frames late).
    pub pass_frame: u64,
    /// Commands applied in the last frame.
    pub commands_applied: u32,
    /// Committed batches waiting.
    pub batches_waiting: u32,
    /// Bytes of command data waiting.
    pub queue_bytes_used: u64,
    /// Bytes uploaded to the GPU in the last second (only the panels' own pictures are counted).
    pub upload_bytes_last_second: u64,
    /// Panels alive.
    pub panels: u32,
    /// Bytes of the panels' pictures.
    pub panel_texture_bytes: u64,
    /// The 2D drawings: how many there are, how many were redrawn in the last frame, their CPU and
    /// GPU time, the redraws so far and the bytes of the panel textures they are drawn into.
    pub drawings: crate::drawings::DrawingStats,
}
