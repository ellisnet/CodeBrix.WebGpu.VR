//! `hmd-tool led-release`: a look-at-the-rings check of the LED release
//! (`codebrix_hmd_wmr::controller::release`), needing no headset and no cameras.
//!
//! 1. Both connected controllers are taken into use as a session takes them (calibration,
//!    start commands, clock reset, LED sync on at an ordinary intensity, fixed offset), so
//!    their rings light brightly. The timesyncs name frames of a fixed 33.3 ms cycle that
//!    starts when the command starts: without cameras nothing needs the pulses to fall in
//!    a camera frame, only that the controller follows the sync (as it does with any
//!    valid timesync).
//! 2. After `--bright-seconds`, each controller is released with the chosen variant (or
//!    not at all, `--variant none`: the behaviour before the release existed), and its
//!    line says what happened.
//! 3. The program then stays alive for `--seconds` WITHOUT sending anything more (the
//!    controllers stay open, nothing is read or written), so the rings can be watched
//!    while it runs, and after it has gone.
//!
//! What to do: switch both controllers on, lay them still on the desk (a controller that
//! is moved lights its ring dimly by itself, which would hide the result), run the
//! command and watch the rings. The tool says when they should be BRIGHT (a few seconds
//! after the start, once each controller's calibration is read and three timesyncs have
//! gone out), prints one line per controller with what the release sent and what was
//! answered, then says what the rings should look like now. The judgement is by eye: the
//! controllers' status bytes are no test of the ring's state (see
//! `codebrix_hmd_wmr::controller::release`: one controller's status bytes read as before
//! any program had taken it while its ring stayed lit, the other's still showed the last
//! timesync while its ring went idle).
//!
//! OBSERVED on the 2017 Samsung HMD Odyssey's controllers: `reinit` (the default) put both
//! rings back into their own idle state (off while still); `reset-sync` left the right
//! ring lit steadily at a low brightness; `none`, the control, left both bright after the
//! program had gone; `dim` and `off-packet` were not tried. A sibling controller model is
//! checked the same way, and any program built on the library can be given another
//! variant through the environment variable `CODEBRIX_HMD_LED_RELEASE`. Switching a
//! controller off and on always restores it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use codebrix_hmd_core::{Controller, Hand, HmdError, HmdResult};
use codebrix_hmd_wmr::controller::led::{FrameAnchor, LedControl, LedSyncSettings};
use codebrix_hmd_wmr::controller::release::LedRelease;
use codebrix_hmd_wmr::controller::{FoundController, WmrController, find_controllers};

/// The intensity the rings are lit at (the library's default start value,
/// `LedSyncSettings::default()`; in a live session the brightness loop moves it within
/// the controllers' range of 1 to 399).
const BRIGHT_INTENSITY: u16 = 200;

/// Options of `led-release`.
#[derive(Debug, Clone, PartialEq)]
pub struct LedReleaseOptions {
    /// The release variant (`--variant`; default: the library's default).
    pub variant: LedRelease,
    /// How long the rings are lit before the release (`--bright-seconds`, default 5).
    pub bright_seconds: f64,
    /// How long the program stays alive after the release (`--seconds`, default 10).
    pub seconds: f64,
    /// The intensity the rings are lit at (`--intensity`, default 200).
    pub intensity: u16,
}

impl LedReleaseOptions {
    /// Parses `[--variant NAME] [--bright-seconds S] [--seconds S] [--intensity I]`.
    pub fn parse(args: &[&str]) -> Result<Self, String> {
        let mut o = Self { variant: LedRelease::default(), bright_seconds: 5.0, seconds: 10.0, intensity: BRIGHT_INTENSITY };
        let mut it = args.iter();
        while let Some(&arg) = it.next() {
            let mut value = || it.next().copied().ok_or_else(|| format!("{arg} needs a value"));
            let seconds = |v: &str, max: f64| v.parse::<f64>().ok().filter(|s| s.is_finite() && *s >= 0.0 && *s <= max);
            match arg {
                "--variant" => {
                    let v = value()?;
                    o.variant = LedRelease::parse(v).ok_or_else(|| {
                        format!("--variant must be one of {}, not {v}", LedRelease::ALL.map(LedRelease::name).join(", "))
                    })?;
                }
                "--bright-seconds" => {
                    let v = value()?;
                    o.bright_seconds = seconds(v, 120.0).ok_or_else(|| format!("--bright-seconds must be 0 to 120, not {v}"))?;
                }
                "--seconds" => {
                    let v = value()?;
                    o.seconds = seconds(v, 600.0).ok_or_else(|| format!("--seconds must be 0 to 600, not {v}"))?;
                }
                "--intensity" => {
                    let v = value()?;
                    o.intensity = v.parse().ok().filter(|i| (1..=399).contains(i)).ok_or_else(|| format!("--intensity must be 1 to 399, not {v}"))?;
                }
                other => return Err(format!("unknown option {other}")),
            }
        }
        Ok(o)
    }
}

/// What a controller's thread hands back.
enum Report {
    /// Streaming, its LEDs synchronised.
    Lit(Hand),
    /// Released (the line is printed by the driver); the controller is kept open.
    Released(Box<WmrController>),
    /// It failed.
    Failed(Hand, HmdError),
}

fn hand_name(hand: Hand) -> &'static str {
    if hand == Hand::Left { "left" } else { "right" }
}

/// One controller: open, calibrate, start with the LED sync on, poll until `release`, then
/// release it and hand it back still open.
fn controller_thread(found: FoundController, hand: Hand, options: LedReleaseOptions, anchor: FrameAnchor, release: Arc<AtomicBool>, tx: mpsc::Sender<Report>) {
    let run = || -> HmdResult<WmrController> {
        let mut c = WmrController::open(&found)?;
        let settings = LedSyncSettings { enabled: true, intensity: options.intensity, offset_us: 0, auto_intensity: false, ..LedSyncSettings::default() };
        c.set_led_control(Some(Arc::new(LedControl::new(settings, Arc::new(move || Some(anchor))))));
        c.set_led_release(Some(options.variant));
        c.read_calibration()?;
        c.start()?;
        let mut events = Vec::new();
        let mut lit = false;
        while !release.load(Ordering::SeqCst) {
            events.clear();
            c.poll_events(Duration::from_millis(10), &mut events)?;
            if !lit && c.led_sync_counters().timesyncs >= 3 {
                lit = true;
                let _ = tx.send(Report::Lit(hand));
            }
        }
        c.release_leds();
        Ok(c)
    };
    let _ = tx.send(match run() {
        Ok(c) => Report::Released(Box::new(c)),
        Err(e) => Report::Failed(hand, e),
    });
}

/// Runs `led-release`.
pub fn run(options: &LedReleaseOptions) -> HmdResult<()> {
    let profile = crate::profile::required()?;
    let mut found: Vec<(Hand, FoundController)> = Vec::new();
    for f in find_controllers(&profile)? {
        if let Some(h) = f.hand
            && !found.iter().any(|(hh, _)| *hh == h)
        {
            found.push((h, f));
        }
    }
    if found.is_empty() {
        return Err(HmdError::NotFound("no controller is connected: switch both on with a short press of their Windows buttons, then run this again".into()));
    }
    println!(
        "LED release check: variant {}; {} controller(s): {}",
        options.variant.name(),
        found.len(),
        found.iter().map(|(h, _)| hand_name(*h)).collect::<Vec<_>>().join(" and ")
    );
    println!("reading the controllers' calibration and taking their LEDs (a few seconds) ...");
    let anchor = FrameAnchor { host_ns: codebrix_hmd_wmr::monotonic_ns(), period_ns: 33_333_333 };
    let release = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel();
    let mut threads = Vec::new();
    for (hand, f) in found.iter().cloned() {
        let (options, release, tx) = (options.clone(), Arc::clone(&release), tx.clone());
        threads.push(std::thread::Builder::new().name("hmd-led-release".into()).spawn(move || controller_thread(f, hand, options, anchor, release, tx))?);
    }
    drop(tx);
    let mut lit = Vec::new();
    let mut kept: Vec<Box<WmrController>> = Vec::new();
    let mut failed = Vec::new();
    let waited = Instant::now();
    while lit.len() + failed.len() < found.len() {
        match rx.recv_timeout(Duration::from_secs(30).saturating_sub(waited.elapsed())) {
            Ok(Report::Lit(h)) => lit.push(h),
            Ok(Report::Failed(h, e)) => {
                println!("{} controller: {e}", hand_name(h));
                failed.push(h);
            }
            Ok(Report::Released(c)) => kept.push(c),
            Err(_) => break,
        }
    }
    if lit.is_empty() {
        // (A controller that started after all is released by its thread before it ends.)
        release.store(true, Ordering::SeqCst);
        for t in threads {
            let _ = t.join();
        }
        return Err(HmdError::Timeout("no controller took its LEDs within 30 s".into()));
    }
    println!(
        "rings should be BRIGHT now ({} lit at intensity {}): look at them for {:.0} s",
        lit.iter().map(|h| hand_name(*h)).collect::<Vec<_>>().join(" and "),
        options.intensity,
        options.bright_seconds
    );
    std::thread::sleep(Duration::from_secs_f64(options.bright_seconds));
    println!("releasing ({}) ...", options.variant.name());
    release.store(true, Ordering::SeqCst);
    for t in threads {
        let _ = t.join();
    }
    for report in rx.try_iter() {
        match report {
            Report::Released(c) => kept.push(c),
            Report::Failed(h, e) => println!("{} controller: {e}", hand_name(h)),
            Report::Lit(_) => {}
        }
    }
    let rings = if options.variant == LedRelease::None { "rings should still be BRIGHT (nothing was sent: the control)" } else { "rings should now be dim or off" };
    println!("{rings}: look at them; nothing more is sent to the controllers; this program stays alive for {:.0} s", options.seconds);
    std::thread::sleep(Duration::from_secs_f64(options.seconds));
    println!("exiting now: the rings should stay as they are after the program has gone");
    // The controllers were released (or the variant is none): closing them sends nothing.
    drop(kept);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_are_parsed() {
        let o = LedReleaseOptions::parse(&[]).unwrap();
        assert_eq!((o.variant, o.bright_seconds, o.seconds, o.intensity), (LedRelease::Reinit, 5.0, 10.0, 200));
        let o = LedReleaseOptions::parse(&["--variant", "none", "--seconds", "20", "--bright-seconds", "3", "--intensity", "399"]).unwrap();
        assert_eq!((o.variant, o.bright_seconds, o.seconds, o.intensity), (LedRelease::None, 3.0, 20.0, 399));
        assert!(LedReleaseOptions::parse(&["--variant", "off"]).is_err());
        assert!(LedReleaseOptions::parse(&["--intensity", "0"]).is_err());
        assert!(LedReleaseOptions::parse(&["--seconds"]).is_err());
    }
}
