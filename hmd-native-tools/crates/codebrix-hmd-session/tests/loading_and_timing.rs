//! The loading display and the per-stage GPU times on a headless session WITH a GPU (every test
//! prints SKIPPED and passes without one).
//!
//! * A session opened with the loading display up draws nothing of the world while loading (the
//!   eye images are the field's colour wherever the line is not), loads a model under it, reports
//!   `LoadingReady` only after the model is ready and warmed, and shows the world once the field has
//!   faded out.
//! * The stage times come back: both eyes and the work before them in two passes, one figure for
//!   both eyes in one pass (flagged), the tone pass with bloom on the HDR path, the interface pass
//!   while the loading field is drawn.

/// The model types the test writer takes (its `super::model`).
mod model {
    pub use codebrix_hmd_graphics::glam::Vec3;
    pub use codebrix_hmd_graphics::wgpu;
    pub use codebrix_hmd_graphics::{AnimationInterpolation, AnimationPath, MaterialAlphaMode, ModelData, ModelMaterial, ModelTextureSlot};
}
#[path = "../../codebrix-hmd-graphics/tests/support/cbmd_writer.rs"]
mod cbmd_writer;
#[path = "../../codebrix-hmd-graphics/tests/support/figure.rs"]
mod figure;

use std::sync::Arc;

use codebrix_hmd_graphics::glam::{Mat4, Vec3};
use codebrix_hmd_runtime::offscreen::ScriptedFrame;
use codebrix_hmd_session::scene::{SceneCommand, instance_flags};
use codebrix_hmd_session::{Command, EventKind, HandleKind, HeadlessOptics, HeadlessOptions, LoadingCommand, LoadingOptions, LoadingPhase, Session, SessionOptions};

fn open(base: SessionOptions, timing: bool) -> Option<Session> {
    let options = HeadlessOptions { gpu: true, gpu_timing: timing, optics: HeadlessOptics::Synthetic, eye_size: Some((320, 320)), base, ..HeadlessOptions::default() };
    match Session::open_headless(options, None) {
        Ok(s) => Some(s),
        Err(e) => {
            eprintln!("SKIPPED (no GPU): {e}");
            None
        }
    }
}

fn step(s: &Session) -> codebrix_hmd_session::FrameSnapshot {
    s.step(&ScriptedFrame::head(codebrix_hmd_runtime::codebrix_hmd_core::Pose::IDENTITY)).expect("a step")
}

fn model_and_instance(s: &Session) -> (codebrix_hmd_session::Handle, codebrix_hmd_session::Handle) {
    let blob: Arc<[u8]> = Arc::from(cbmd_writer::write_models(&[&figure::figure()]));
    let m = s.create(HandleKind::Model, |h| Command::Scene(Box::new(SceneCommand::ModelCreate { handles: vec![h], blob, pace: Some(codebrix_hmd_graphics::UploadPace::default()) }))).unwrap();
    let i = s.create(HandleKind::ModelInstance, |h| Command::Scene(Box::new(SceneCommand::InstanceCreate { handle: h, model: m, world: Mat4::from_scale(Vec3::splat(2.0)) * Mat4::from_translation(Vec3::new(0.0, -0.5, -1.5)), flags: instance_flags::VISIBLE }))).unwrap();
    (m, i)
}

/// The sRGB byte of a linear value.
fn srgb(v: f32) -> u8 {
    let e = if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
    (e.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// The share of pixels within 2 of `rgb`.
fn share_of(pixels: &[u8], rgb: [u8; 3]) -> f64 {
    let n = pixels.len() / 4;
    let hits = pixels.chunks_exact(4).filter(|p| (0..3).all(|c| (i32::from(p[c]) - i32::from(rgb[c])).abs() <= 2)).count();
    hits as f64 / n as f64
}

#[test]
fn the_world_is_hidden_while_loading_and_shown_once_ready_warmed_and_faded() {
    let color = [0.9f32, 0.85, 0.7];
    let base = SessionOptions { loading_at_start: Some(LoadingOptions { color, text: None, fade_out: 0.2, ..LoadingOptions::default() }), ..SessionOptions::default() };
    let Some(s) = open(base, false) else { return };
    let (m, _) = model_and_instance(&s);
    s.command(Command::Loading(LoadingCommand::End { when_ready: true })).unwrap();
    let field = [srgb(color[0]), srgb(color[1]), srgb(color[2])];
    let mut events = Vec::new();
    let mut phases = Vec::new();
    let mut hidden_checked = 0;
    for _ in 0..600 {
        let f = step(&s);
        let phase = s.shared().loading.lock().unwrap().phase;
        phases.push(phase);
        events.extend(s.poll_events(256));
        // While loading or warming the eyes show the field alone (no line was asked for).
        if matches!(phase, LoadingPhase::Loading | LoadingPhase::Warming) {
            let (_, _, pixels) = s.capture_eyes(2).unwrap();
            assert!(share_of(&pixels, field) > 0.999, "frame {}: the field covers everything ({:?})", f.frame, phase);
            hidden_checked += 1;
        }
        if phase == LoadingPhase::Idle && phases.contains(&LoadingPhase::FadingOut) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(hidden_checked > 3, "{hidden_checked}");
    let pos = |k: EventKind| events.iter().position(|e| e.kind == k && (k != EventKind::ResourceReady || e.handle == m.0));
    let (ready, model_ready, ended) = (pos(EventKind::LoadingReady), pos(EventKind::ResourceReady), pos(EventKind::LoadingEnded));
    assert!(model_ready.is_some() && ready.is_some() && ended.is_some(), "{:?}", events.iter().map(|e| e.kind).collect::<Vec<_>>());
    assert!(model_ready < ready && ready < ended, "the model, then ready, then ended");
    let report = *s.shared().loading.lock().unwrap();
    assert!(report.warm_frames >= codebrix_hmd_session::loading::MIN_WARM_FRAMES, "{report:?}");
    // The world now: the model is drawn (not the field, not only the fog).
    step(&s);
    let (_, _, pixels) = s.capture_eyes(2).unwrap();
    assert!(share_of(&pixels, field) < 0.5, "the world is shown");
}

#[test]
fn stage_times_come_back_for_two_passes_one_pass_and_the_hdr_path() {
    for multiview in [1u8, 2] {
        let mut base = SessionOptions::default();
        base.settings.multiview = multiview;
        let Some(s) = open(base, true) else { return };
        let (_, _) = model_and_instance(&s);
        for _ in 0..60 {
            step(&s);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let st = s.statistics();
        if st.pass_flags & 1 == 0 {
            eprintln!("SKIPPED: this GPU writes no timestamps");
            return;
        }
        let one_pass = s.info().multiview;
        assert!(st.pass_ms[0] > 0.0 && st.pass_frame > 0, "{:?}", st.pass_ms);
        if one_pass {
            assert_eq!(st.pass_flags & 2, 2, "one pass is flagged");
            assert_eq!(st.pass_ms[1], 0.0, "and the right eye has no figure of its own");
        } else {
            assert_eq!(st.pass_flags & 2, 0);
            assert!(st.pass_ms[1] > 0.0, "{:?}", st.pass_ms);
        }
        // The eyes' stages add up to about the whole eye time the display measures (the marks sit
        // between the passes the eye timestamps bracket).
        assert!(st.pass_ms[0] + st.pass_ms[1] + st.pass_ms[3] < st.gpu_ms_max * 2.0 + 1.0, "{:?} against {}", st.pass_ms, st.gpu_ms_max);
        // The HDR path: the tone pass and bloom have their stage.
        s.command(Command::Scene(Box::new(SceneCommand::Effect(Box::new(codebrix_hmd_session::scene::EffectCommand::Bloom(Some(codebrix_hmd_graphics::BloomSettings::default()))))))).unwrap();
        s.command(Command::Scene(Box::new(SceneCommand::ToneMapping { operator: codebrix_hmd_graphics::ToneMapOperator::default(), exposure: 1.0, hdr: true }))).unwrap();
        // (A headless session times one frame in 30: enough frames for a timed one with the change.)
        for _ in 0..90 {
            step(&s);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let st = s.statistics();
        assert!(st.pass_ms[6] > 0.0, "the tone pass and bloom: {:?}", st.pass_ms);
        // The loading field: drawn by the interface.
        s.command(Command::Loading(LoadingCommand::Begin(LoadingOptions::default()))).unwrap();
        // (A headless session times one frame in 30: enough frames for a timed one with the change.)
        for _ in 0..90 {
            step(&s);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let st = s.statistics();
        assert!(st.pass_ms[7] > 0.0, "the interface pass (the loading field): {:?}", st.pass_ms);
    }
}

