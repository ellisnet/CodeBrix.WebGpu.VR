//! A short device-present check of a LIVE session through the session layer (the same
//! path the C interface takes): opens the headset the profile describes, shows a
//! head-locked panel for a few seconds, reads the frames (head pose from the sensors, the
//! wear sensor, the controllers' states) and the events, then closes cleanly.
//!
//!   cargo run --release --offline -p codebrix-hmd-session --example live_check -- \
//!       --profile PROFILE.json [--seconds 6]
//!
//! Nobody needs to wear the headset. Opening (and closing) the display blanks the computer's
//! own screen for about a second (OBSERVED on the development machine).

use std::time::{Duration, Instant};

use codebrix_hmd_session::codebrix_hmd_runtime::codebrix_hmd_core::glam::{Quat, Vec2, Vec3};
use codebrix_hmd_session::codebrix_hmd_runtime::codebrix_hmd_core::Pose;
use codebrix_hmd_session::codebrix_hmd_runtime::{Anchor, PanelLayer, PanelPlacement, PixelRect, RgbaImage};
use codebrix_hmd_session::{Command, EventKind, Session, SessionOptions};

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    let profile_path = value("--profile").ok_or("usage: live_check --profile PROFILE.json [--seconds N]")?;
    let seconds: f64 = value("--seconds").map_or(Ok(6.0), |s| s.parse().map_err(|_| "--seconds needs a number".to_string()))?;
    let profile = std::fs::read_to_string(&profile_path).map_err(|e| format!("{profile_path}: {e}"))?;
    let opened = Instant::now();
    let session = Session::open(SessionOptions::default(), &profile).map_err(|e| format!("open: {e}"))?;
    println!("opened in {:.1} s: {:?}", opened.elapsed().as_secs_f64(), session.info());
    // A head-locked panel: "LIVE CHECK" on a dark plate, 1.5 m ahead.
    let mut picture = RgbaImage::filled(512, 128, [0, 0, 0, 0]);
    picture.fill_rect(PixelRect { x: 0, y: 0, width: 512, height: 128 }, 20, [10, 14, 30, 220]);
    picture.draw_text("LIVE CHECK", 256, 64, 8, [255, 222, 40, 255]);
    let panel = session
        .panel_create(PanelPlacement { anchor: Anchor::Head, pose: Pose::new(Quat::IDENTITY, Vec3::new(0.0, 0.0, -1.5)), size: Vec2::new(0.8, 0.2), layer: PanelLayer::Overlay })
        .map_err(|e| e.to_string())?;
    session.command(Command::PanelPixels { handle: panel, width: 512, height: 128, dirty: None, rgba: picture.pixels }).map_err(|e| e.to_string())?;
    let start = Instant::now();
    let mut last = 0;
    let mut frames = 0u64;
    let mut first = None;
    let mut newest = None;
    while start.elapsed().as_secs_f64() < seconds {
        if let Some(f) = session.wait_frame(last, Duration::from_millis(200)).map_err(|e| e.to_string())? {
            frames += 1;
            last = f.frame;
            first.get_or_insert(f);
            newest = Some(f);
        }
    }
    let (first, newest) = (first.ok_or("no frame arrived")?, newest.ok_or("no frame arrived")?);
    let fps = (newest.frame - first.frame) as f64 / (newest.time - first.time).max(1e-6);
    println!(
        "frames: {frames} read (frame numbers {} to {}), about {fps:.1} per second in the session's time",
        first.frame, newest.frame
    );
    println!(
        "head (room): orientation {:?}, position {:?}; position tracked {}; worn {}; eye separation {:.1} mm; lens separation {:.1} mm",
        newest.head_room.orientation, newest.head_room.position, newest.head_position_tracked, newest.worn, newest.eye_separation_mm, newest.lens_separation_mm
    );
    println!("controllers: left status {}, right status {}", newest.hands[0].status, newest.hands[1].status);
    println!("panel status: {:?}", session.resource_status(panel).map_err(|e| e.to_string())?);
    let stats = session.statistics();
    println!("statistics: {} frames, update {:.3} ms, record {:.3} ms, {} panels", stats.frames, stats.cpu_update_ms, stats.cpu_record_ms, stats.panels);
    let closing = Instant::now();
    session.close().map_err(|e| format!("close: {e}"))?;
    println!("closed in {:.1} s; state {:?}", closing.elapsed().as_secs_f64(), session.state());
    let events = session.poll_events(usize::MAX);
    let logs = events.iter().filter(|e| e.kind == EventKind::Log).count();
    println!("events: {} ({} log lines); others: {:?}", events.len(), logs, events.iter().filter(|e| e.kind != EventKind::Log).map(|e| e.kind).collect::<Vec<_>>());
    // The start-up lines, the once-a-second status lines and the summary.
    for e in events.iter().filter(|e| e.kind == EventKind::Log && (e.text.contains("fps") || e.text.contains("refresh") || e.text.contains("output ") || e.text.contains("closed down") || e.text.contains("GPU scene"))) {
        println!("  log: {}", e.text);
    }
    Ok(())
}
