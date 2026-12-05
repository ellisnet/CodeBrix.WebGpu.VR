//! A HEADLESS session stepped from many threads keeps ONE set of 2D drawings: its drawings live on
//! the session's own drawing thread, so a step from a new thread neither makes them again nor
//! leaks the old ones; closing the session drops them all. The proof is the process's object
//! counts (`drawings::debug_counts`), which is why this test has a test binary of its own (no other
//! test makes drawings in this process). Needs a GPU (SKIPPED without one).

use std::path::PathBuf;

use codebrix_hmd_runtime::codebrix_hmd_core::Pose;
use codebrix_hmd_runtime::offscreen::ScriptedFrame;
use codebrix_hmd_runtime::{PanelPlacement, codebrix_hmd_core::glam::Vec2};
use codebrix_hmd_session::drawing_services as services;
use codebrix_hmd_session::drawings::{self, AttachSpec, ClockChange, clock_bits, default_look};
use codebrix_hmd_session::{EventKind, HeadlessOptics, HeadlessOptions, Session};

fn assets() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../tests/assets")
}

fn step(s: &Session) {
    s.step(&ScriptedFrame::head(Pose::IDENTITY)).expect("a step");
}

/// The session as the C interface hands it to its callers: any thread may call it (the session
/// serializes its calls itself). `Session` holds the drawings' clocks, whose playback controllers
/// share easing curves through `Rc`, so it is not `Sync` to the compiler; the C interface reaches it
/// through a pointer, as this does.
struct AnyThread(*const Session);

// SAFETY: as the C interface: the session outlives the scoped threads, and its own lock serializes
// every call made through the pointer.
unsafe impl Send for AnyThread {}
// SAFETY: as above.
unsafe impl Sync for AnyThread {}

impl AnyThread {
    fn get(&self) -> &Session {
        // SAFETY: the pointer is to a session that outlives every use (see above).
        unsafe { &*self.0 }
    }
}

fn at(s: &Session, d: codebrix_hmd_session::Handle, time: f64) {
    s.drawing_clock_set(d, ClockChange { mask: clock_bits::FIXED, time, playing: false, speed: 1.0, looping: false, max_step: 0.1, duration: 0.0, frames_per_second: 0.0 }).unwrap();
}

#[test]
fn steps_from_new_threads_keep_one_set_of_drawings_and_closing_drops_them() {
    let options = HeadlessOptions { gpu: true, optics: HeadlessOptics::Synthetic, eye_size: Some((320, 320)), ..HeadlessOptions::default() };
    let s = match Session::open_headless(options, None) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("SKIPPED (no GPU): {e}");
            return;
        }
    };
    let roboto = std::fs::read(assets().join("fonts/Roboto/Roboto-Regular.ttf")).expect("Roboto");
    let open_sans = std::fs::read(assets().join("fonts/OpenSans/OpenSans-Regular.ttf")).expect("Open Sans");
    let fonts = vec![services::font_create(roboto, "Roboto", Vec::new()).unwrap(), services::font_create(open_sans, "Open Sans", Vec::new()).unwrap()];
    let blob = std::fs::read(assets().join("cbds/tracks-camera-timeline.cbds")).expect("a fixture");
    let panel = s.panel_create(PanelPlacement::head(1.2, 0.0, Vec2::new(0.8, 0.45))).unwrap();
    s.batch_begin().unwrap();
    let d = s.drawing_create().unwrap();
    s.drawing_scene_set(d, &blob, &fonts).unwrap();
    s.panel_drawing_attach(panel, Some(AttachSpec { drawing: d, wipe: None, width: 256, height: 144, look: default_look(), second_look: default_look(), refraction_blob: None, refraction_layers: [0, 0], stereo: None })).unwrap();
    s.batch_commit().unwrap();
    step(&s);
    let _ = s.poll_events(1024);
    assert_eq!(drawings::debug_counts(), (1, 1, 0), "one drawing, one bound part");

    // Eight threads, each stepping three frames at a new time: every frame draws, nothing is made again.
    let mut frame = 0;
    let shared = AnyThread(&s);
    for _ in 0..8 {
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let s = shared.get();
                for _ in 0..3 {
                    frame += 1;
                    at(s, d, f64::from(frame) * 0.1);
                    step(s);
                    assert_eq!(s.statistics().drawings.rendered, 1, "drawn at its new time from a new thread");
                }
            });
        });
        assert_eq!(drawings::debug_counts(), (1, 1, 0), "still one drawing and one bound part after steps from a new thread");
    }
    let failures = s.poll_events(4096).into_iter().filter(|e| e.kind == EventKind::ResourceFailed).count();
    assert_eq!(failures, 0, "nothing had to be made again");
    assert_eq!(s.statistics().drawings.redraws_total, 25);

    s.close().unwrap();
    drop(s);
    assert_eq!(drawings::debug_counts(), (0, 0, 0), "a closed session holds no drawing natively");
    for f in fonts {
        assert!(services::font_destroy(f));
    }
}
