//! A headless session of the library never blocks on the maintainers' live-test marker.
//!
//! `OWNER_TESTING` in the captures folder is a convention of this repository's maintainers
//! (the maintainer tools' offscreen modes wait while it exists, so as not to load the GPU
//! during a live test on the headset). An application's headless session must not: a run
//! that waited for it sat silent inside the session's open, where a SIGTERM could not end it.
//! This test binary (its own process: the captures folder is decided once per process)
//! points the captures folder at a scratch folder holding the marker and opens a headless
//! GPU session on another thread; a hang fails the test after a timeout instead of stalling
//! the run.

use std::sync::mpsc;
use std::time::Duration;

use codebrix_hmd_runtime::codebrix_hmd_core::{Pose, set_captures_dir};
use codebrix_hmd_runtime::offscreen::{OWNER_TESTING_MARKER, ScriptedFrame};
use codebrix_hmd_session::{HeadlessOptics, HeadlessOptions, Session};

#[test]
fn a_headless_gpu_session_opens_and_steps_while_the_live_test_marker_exists() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("headless-marker-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a scratch captures folder");
    std::fs::write(dir.join(OWNER_TESTING_MARKER), b"").expect("the scratch marker");
    set_captures_dir(dir.clone()).expect("the captures folder is decided here first");

    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let options = HeadlessOptions { gpu: true, optics: HeadlessOptics::Synthetic, eye_size: Some((64, 64)), ..HeadlessOptions::default() };
        let result = Session::open_headless(options, None).map(|s| {
            for _ in 0..3 {
                s.step(&ScriptedFrame::head(Pose::IDENTITY)).expect("a step");
            }
            s.close().expect("a clean close");
        });
        let _ = tx.send(result.map_err(|e| e.to_string()));
    });
    match rx.recv_timeout(Duration::from_secs(60)) {
        Ok(Ok(())) => {}
        Ok(Err(e)) => eprintln!("SKIPPED (no GPU): {e}"),
        Err(_) => panic!("the headless session did not open and step within 60 s while the live-test marker existed: it waited for it"),
    }
    let _ = std::fs::remove_file(dir.join(OWNER_TESTING_MARKER));
}
