//! A device-present measurement of a LIVE session drawing one model (a temple, say): opens the
//! headset the profile describes at a FIXED render scale, loads a CBMD model blob (made by the
//! managed side's model loader), places it in front of the head, and prints once a second the
//! GPU time of the eye passes, the CPU time of the frame's update and render, whether the
//! frame was drawn in one pass (multiview), and the refreshes missed. Set
//! CODEBRIX_HMD_MULTIVIEW=off|on|auto to measure one mode or the other with the same program.
//!
//!   cargo run --release --offline -p codebrix-hmd-session --example live_scene_cost -- \
//!       --profile PROFILE.json --blob MODEL.cbmd [--seconds 20] [--scale 0.75] [--at X,Y,Z]
//!
//! `--at` is where the model's origin is put relative to the head at the start (default
//! 0,-1.6,-12: on the floor, 12 m ahead). Nobody needs to wear the headset (the view is wherever
//! the unworn headset faces); opening and closing the display blanks the computer's own screen
//! for about a second.

use std::sync::Arc;
use std::time::{Duration, Instant};

use codebrix_hmd_session::codebrix_hmd_graphics::glam::{Mat4, Vec3};
use codebrix_hmd_session::codebrix_hmd_runtime::RenderScale;
use codebrix_hmd_session::scene::{SceneCommand, instance_flags};
use codebrix_hmd_session::{Command, EventKind, HandleKind, Session, SessionOptions};

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    let usage = "usage: live_scene_cost --profile PROFILE.json --blob MODEL.cbmd [--seconds N] [--scale S] [--at X,Y,Z]";
    let profile_path = value("--profile").ok_or(usage)?;
    let blob_path = value("--blob").ok_or(usage)?;
    let seconds: f64 = value("--seconds").map_or(Ok(20.0), |s| s.parse().map_err(|_| "--seconds needs a number".to_string()))?;
    let scale: f32 = value("--scale").map_or(Ok(0.75), |s| s.parse().map_err(|_| "--scale needs a number".to_string()))?;
    let at: Vec<f32> = value("--at").unwrap_or_else(|| "0,-1.6,-12".to_string()).split(',').map(|v| v.trim().parse::<f32>().map_err(|_| "--at needs X,Y,Z".to_string())).collect::<Result<_, _>>()?;
    if at.len() != 3 {
        return Err("--at needs X,Y,Z".into());
    }
    let profile = std::fs::read_to_string(&profile_path).map_err(|e| format!("{profile_path}: {e}"))?;
    let blob: Arc<[u8]> = Arc::from(std::fs::read(&blob_path).map_err(|e| format!("{blob_path}: {e}"))?);
    let mut options = SessionOptions::default();
    options.settings.render_scale = RenderScale::Fixed(scale);
    let session = Session::open(options, &profile).map_err(|e| format!("open: {e}"))?;
    println!("opened: {:?}", session.info());
    session.batch_begin().map_err(|e| e.to_string())?;
    let model = session.create_many(HandleKind::Model, 1, |handles| Command::Scene(Box::new(SceneCommand::ModelCreate { handles, blob, pace: None }))).map_err(|e| e.to_string())?[0];
    let world = Mat4::from_translation(Vec3::new(at[0], at[1], at[2]));
    session
        .create(HandleKind::ModelInstance, |handle| Command::Scene(Box::new(SceneCommand::InstanceCreate { handle, model, world, flags: instance_flags::VISIBLE | instance_flags::CASTS_SHADOWS | instance_flags::RECEIVES_SHADOWS })))
        .map_err(|e| e.to_string())?;
    session.batch_commit().map_err(|e| e.to_string())?;
    let start = Instant::now();
    let mut next = 1.0;
    let mut missed_before = 0;
    let mut last = 0;
    let mut one_pass = 0u32;
    let mut frames = 0u32;
    while start.elapsed().as_secs_f64() < seconds {
        if let Some(f) = session.wait_frame(last, Duration::from_millis(200)).map_err(|e| e.to_string())? {
            last = f.frame;
            frames += 1;
            if session.info().multiview {
                one_pass += 1;
            }
        }
        if start.elapsed().as_secs_f64() >= next {
            next += 1.0;
            let s = session.statistics();
            let t = session.shared().tables.lock().unwrap_or_else(|e| e.into_inner()).stats;
            println!(
                "[{:5.1} s] GPU {:.2} ms (max {:.2}), CPU update {:.3} ms render {:.3} ms, one-pass frames {one_pass}/{frames}, missed {}, model ready {}, triangles per eye {}",
                start.elapsed().as_secs_f64(),
                s.gpu_ms_mean,
                s.gpu_ms_max,
                s.cpu_update_ms,
                s.cpu_record_ms,
                s.missed_frames - missed_before,
                session.resource_status(model).map_err(|e| e.to_string())? == 2,
                t.triangles_per_eye
            );
            missed_before = s.missed_frames;
            one_pass = 0;
            frames = 0;
        }
    }
    session.close().map_err(|e| format!("close: {e}"))?;
    let events = session.poll_events(usize::MAX);
    for e in events.iter().filter(|e| e.kind == EventKind::Log && (e.text.contains("refresh") || e.text.contains("GPU scene (both"))) {
        println!("  log: {}", e.text);
    }
    Ok(())
}
