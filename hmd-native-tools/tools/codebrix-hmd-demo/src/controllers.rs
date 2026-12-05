//! The motion controllers in the demo: where they come from (the real Bluetooth
//! controllers, or scripted ones in the self-tests), what is printed about them, the
//! heading-alignment gesture, and the per-frame boxes for the scene.
//!
//! Heading alignment, as told to the wearer at start-up: a controller that has just been
//! switched on is **parked**: drawn hovering in front of the wearer (left one front-left,
//! right one front-right), striped and slowly pulsing inside a white halo, without a ray,
//! not moving with the physical controller. To align it, hold it out pointing straight
//! ahead, where you look, and tap its menu button (the small raised one; pressed for less
//! than 0.6 s, counted once per tap); from then on it follows the physical controller. A
//! later tap aligns it again (to correct drift). Only a menu tap un-parks a controller.
//! With LED position tracking switched on (`--controller-position`) the manager applies the
//! menu button alignment rule (`codebrix_hmd_tracking::controllers`): the cameras judge
//! each tap (refused unless one good recent measurement shows the controller held where
//! its parked picture is shown, pointing as shown) and, at an accepted tap, give its
//! heading; an active controller's heading is also straightened from the cameras when it is
//! held still at its alignment place, or when it comes back into view after missing a
//! while. Otherwise the cameras only move an aligned controller to its measured place.
//! A parked controller's camera "ghost" (what the tap judgement assumes is shown: ALWAYS -
//! the tuning value `ghost_controllers` false is refused) is drawn see-through, and the parked
//! picture's arrow turns green while a tap would count, as the runtime's activation flow
//! draws them (`crate::controller_model`). A controller switched off and on again
//! is parked again. A Windows button alone has no function in the demo (holding it switches the
//! controller off). Recentring the head (both controllers' Windows buttons pressed together
//! briefly, or putting the headset on) turns the controllers and the parking places by the
//! same angle, so they stay aligned. The headset's volume buttons do nothing in the demo.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use codebrix_hmd_core::glam::{EulerRot, Quat, Vec2, Vec3};
use codebrix_hmd_core::{ButtonSet, Controller, ControllerButton, ControllerInput, Hand, HmdError, HmdResult, Pose};
use codebrix_hmd_tracking::controllers::{
    BothButtonsTap, ButtonTap, ControllerCandidate, ControllerFrame, ControllerManager, ControllerManagerConfig,
    ControllerPhase, ControllerSource, HandSummary, HeadingAlignment, hand_name,
};
use codebrix_hmd_tracking::controller_position::ControllerPositionTracker;
use codebrix_hmd_tracking::synthetic_controllers::{SyntheticControllerSource, SyntheticControllerSpec};
use codebrix_hmd_wmr::controller::{FoundController, WmrController, find_controllers};

use crate::controller_model::{
    TARGETS, TargetState, calibrating_instances, cast, controller_instances, describe_input, ray, ring_radius,
    target_instances,
};
use crate::scene::{Aabb, Instance, colliders};

/// A menu-button press shorter than this is a tap (aligns the heading). Only the menu
/// button aligns: a long hold of the Windows button switches the controller off.
const TAP: Duration = Duration::from_millis(600);
/// The trigger fires at a target when pulled at least this far.
const FIRE: f32 = 0.5;

/// The Windows Mixed Reality controllers paired over Bluetooth, found through hidraw;
/// optionally writing every report they exchange to a raw report file (the format of
/// `hmd-tool controllers --raw`), for replaying a session.
pub struct WmrControllerSource {
    /// The headset profile (the controllers it accepts).
    profile: Arc<codebrix_hmd_profile::HeadsetProfile>,
    /// What the last listing found, by key (the hidraw device node).
    found: Mutex<HashMap<String, FoundController>>,
    /// Where raw reports go, when recording.
    raw: Option<Arc<RawReportWriter>>,
    /// The LED sync every opened controller gets (when controller position tracking runs).
    led_sync: Option<Arc<codebrix_hmd_tracking::led_sync::LedSync>>,
}

/// Writes raw controller reports to a file on a thread of its own (the controllers'
/// threads only hand lines over).
pub struct RawReportWriter {
    sender: Mutex<Option<std::sync::mpsc::Sender<String>>>,
    thread: Mutex<Option<std::thread::JoinHandle<std::io::Result<u64>>>>,
}

impl RawReportWriter {
    /// Creates `path` (which must not exist) and starts the writer.
    pub fn create(path: &std::path::Path) -> HmdResult<Self> {
        use std::io::Write as _;
        let file = std::fs::OpenOptions::new().write(true).create_new(true).open(path)?;
        let (sender, receiver) = std::sync::mpsc::channel::<String>();
        let thread = std::thread::Builder::new()
            .name("hmd-ctrl-record".into())
            .spawn(move || {
                let mut out = std::io::BufWriter::new(file);
                writeln!(out, "{}", codebrix_hmd_wmr::controller::RAW_REPORTS_HEADER)?;
                let mut lines = 0u64;
                for line in receiver {
                    writeln!(out, "{line}")?;
                    lines += 1;
                }
                out.flush()?;
                Ok(lines)
            })
            .map_err(HmdError::Io)?;
        Ok(Self { sender: Mutex::new(Some(sender)), thread: Mutex::new(Some(thread)) })
    }

    fn write(&self, line: String) {
        if let Some(s) = self.sender.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            let _ = s.send(line);
        }
    }

    /// Finishes the file; returns the number of lines written after the header.
    pub fn finish(&self) -> Option<std::io::Result<u64>> {
        self.sender.lock().unwrap_or_else(|e| e.into_inner()).take();
        let thread = self.thread.lock().unwrap_or_else(|e| e.into_inner()).take()?;
        thread.join().ok()
    }
}

impl Drop for RawReportWriter {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

impl WmrControllerSource {
    /// A source of the controllers `profile` accepts.
    pub fn new(profile: Arc<codebrix_hmd_profile::HeadsetProfile>) -> Self {
        Self { profile, found: Mutex::default(), raw: None, led_sync: None }
    }

    /// A source that also writes every controller report to `path`.
    pub fn recording(profile: Arc<codebrix_hmd_profile::HeadsetProfile>, path: &std::path::Path) -> HmdResult<Self> {
        Ok(Self { raw: Some(Arc::new(RawReportWriter::create(path)?)), ..Self::new(profile) })
    }

    /// Hands every controller opened from now on its LED sync (whether timesyncs are
    /// sent is the sync's own setting).
    pub fn with_led_sync(self, led_sync: Option<Arc<codebrix_hmd_tracking::led_sync::LedSync>>) -> Self {
        Self { led_sync, ..self }
    }

    /// The raw report writer, when recording.
    pub fn raw_writer(&self) -> Option<Arc<RawReportWriter>> {
        self.raw.clone()
    }
}

/// A controller whose raw reports are written out after every call.
struct RecordedController {
    inner: WmrController,
    label: &'static str,
    writer: Arc<RawReportWriter>,
}

impl RecordedController {
    fn flush(&mut self) {
        let (reports, discarded) = self.inner.take_raw_reports();
        if discarded > 0 {
            self.writer.write(format!("# {}: {discarded} reports discarded (buffer full)", self.label));
        }
        for r in reports {
            self.writer.write(codebrix_hmd_wmr::controller::raw_report_line(&r, self.label));
        }
    }
}

impl Controller for RecordedController {
    fn model_name(&self) -> &str {
        self.inner.model_name()
    }

    fn hand(&self) -> Option<Hand> {
        self.inner.hand()
    }

    fn read_calibration(&mut self) -> HmdResult<codebrix_hmd_core::ControllerCalibration> {
        let result = self.inner.read_calibration();
        self.flush();
        result
    }

    fn start(&mut self) -> HmdResult<()> {
        let result = self.inner.start();
        self.flush();
        result
    }

    fn poll_events(&mut self, timeout: Duration, events: &mut Vec<codebrix_hmd_core::ControllerEvent>) -> HmdResult<usize> {
        let result = self.inner.poll_events(timeout, events);
        self.flush();
        result
    }

    fn stop(&mut self) -> HmdResult<()> {
        let result = self.inner.stop();
        self.flush();
        result
    }
}

impl ControllerSource for WmrControllerSource {
    fn enumerate(&self) -> HmdResult<Vec<ControllerCandidate>> {
        let found = find_controllers(&self.profile)?;
        let mut map = self.found.lock().unwrap_or_else(|e| e.into_inner());
        map.clear();
        Ok(found
            .into_iter()
            .map(|f| {
                let key = f.device.node.display().to_string();
                let candidate = ControllerCandidate {
                    key: key.clone(),
                    hand: f.hand,
                    name: format!("{} on {}", f.device.name, key),
                };
                map.insert(key, f);
                candidate
            })
            .collect())
    }

    fn open(&self, candidate: &ControllerCandidate) -> HmdResult<Box<dyn Controller>> {
        let found = self.found.lock().unwrap_or_else(|e| e.into_inner()).get(&candidate.key).cloned();
        let found = found.ok_or_else(|| HmdError::NotFound(format!("{} is no longer listed", candidate.key)))?;
        let mut controller = WmrController::open(&found)?;
        controller.set_led_control(self.led_sync.as_ref().zip(found.hand).map(|(sync, hand)| sync.control(hand)));
        match &self.raw {
            Some(writer) => {
                let label = match found.hand {
                    Some(Hand::Left) => "Left",
                    Some(Hand::Right) => "Right",
                    None => "Other",
                };
                let d = &found.device;
                writer.write(format!("# {label} = {} {:04x}:{:04x} \"{}\"", d.node.display(), d.vendor_id, d.product_id, d.name));
                controller.keep_raw_reports(true);
                Ok(Box::new(RecordedController { inner: controller, label, writer: Arc::clone(writer) }))
            }
            None => Ok(Box::new(controller)),
        }
    }
}

/// The start-up text about the controllers. (The 3 to 5 s of calibration reading are
/// observed: in the once-a-second status lines of live runs the controllers were still
/// "calibrating" up to 4 and 5 s after they appeared; the calibration is read over
/// Bluetooth from each controller, see `codebrix_hmd_wmr::controller`.)
pub const START_TEXT: &str = "\
controllers: switch each one on with a short press of its Windows button (holding that button
             switches it off again); it appears within about a second and reads its
             calibration for 3 to 5 s (a pulsing striped cube in its colour where your hand is:
             left orange, right sky blue). Then it is PARKED: it hovers in front of you (left
             one front-left, right one front-right), striped, slowly pulsing inside a white
             halo, with no ray, and does not move with your hand; a big yellow arrow bounces
             above it, pointing down at its menu button, which pulses bright pink. To start
             using it: hold it out pointing straight ahead, where you look, and tap the menu
             button (the small raised one) once; the arrow disappears. From then on it
             follows your hand's rotation, with a ray from its front, at a steady stand-in
             place in front of you (striped). Only the menu tap aligns it, every time. Its
             heading drifts slowly: tap menu again while pointing ahead to line it up again.
             With LED position tracking switched on (--controller-position) the cameras
             judge each tap: hold the controller where its parked picture is, pointing as
             it does, or the tap is refused (the reason is printed); an aligned controller
             is drawn solid where the cameras see it, and its heading is also straightened
             from the cameras when you hold it still there for a second or when it comes
             back into view after missing a while.
recentre:    press BOTH controllers' Windows buttons together, briefly (both down within
             0.3 s, both up again within 1 s; holding a Windows button longer switches that
             controller off): the view's heading and the position origin are reset, the
             controllers stay lined up. Putting the headset on also recentres. The headset's
             volume buttons do nothing in the demo (it has no sound). With only one controller
             there is no manual recentre.
             Trigger: thicker brighter ray and a yellow block growing forward; grip: red side
             blocks; menu: magenta block; Windows: white block; thumbstick: white marker on
             the left panel (yellow panel when clicked); trackpad: right panel green when
             touched, bright green when clicked, white marker under the finger. Point at the
             five grey cubes and pull the trigger: they light up in the controller's colour.";

/// The demo's controllers: the manager plus what the demo does with them each frame.
pub struct Controllers {
    manager: ControllerManager,
    taps: [ButtonTap; 2],
    colliders: Vec<Aabb>,
    rings: [Option<f32>; 2],
    targets: [TargetState; TARGETS.len()],
    target_hits: [u64; TARGETS.len()],
    /// The newest frame of views.
    frame: ControllerFrame,
    /// Render-thread time per update, microseconds.
    update_us: Vec<f64>,
    started: Instant,
    /// LED position tracking, when on.
    optics: Option<Arc<ControllerPositionTracker>>,
    /// The raw report file, when recording.
    raw: Option<Arc<RawReportWriter>>,
    /// Both Windows buttons pressed together: recentre.
    chord: BothButtonsTap,
    recentre_requested: bool,
    /// Recentres asked for this way.
    recentre_chords: u32,
}

impl Controllers {
    /// Starts watching `source` (the real controllers or synthetic ones).
    pub fn start(source: Arc<dyn ControllerSource>) -> HmdResult<Self> {
        let manager = ControllerManager::start(source, ControllerManagerConfig::default())?;
        Ok(Self {
            manager,
            taps: std::array::from_fn(|_| ButtonTap::new(ControllerButton::Menu, TAP)),
            colliders: colliders(),
            rings: [None; 2],
            targets: [TargetState::default(); TARGETS.len()],
            target_hits: [0; TARGETS.len()],
            frame: [None, None],
            update_us: Vec::new(),
            started: Instant::now(),
            optics: None,
            raw: None,
            chord: BothButtonsTap::new(ControllerButton::System),
            recentre_requested: false,
            recentre_chords: 0,
        })
    }

    /// Whether both controllers' Windows buttons were pressed together since the last call
    /// (the demo then recentres).
    pub fn take_recentre_request(&mut self) -> bool {
        std::mem::take(&mut self.recentre_requested)
    }

    /// Plugs LED position tracking in: the manager's position source and motion sink.
    pub fn set_position_tracking(&mut self, optics: Arc<ControllerPositionTracker>) {
        self.manager.set_position_source(Some(optics.clone()));
        self.manager.set_motion_sink(Some(optics.clone()));
        self.optics = Some(optics);
    }

    /// Keeps the raw report file to finish at the end.
    pub fn set_raw_writer(&mut self, raw: Option<Arc<RawReportWriter>>) {
        self.raw = raw;
    }

    /// The manager (for a position source, or turning the world).
    pub fn manager(&self) -> &ControllerManager {
        &self.manager
    }

    /// Updates for a frame whose light leaves the panel at `at`, rendered with the head
    /// pose `head`: prints what happened (`elapsed` stamps the lines), aligns headings on a
    /// menu tap, and returns the boxes to draw after the scene (targets, controllers).
    pub fn update(&mut self, at: Instant, head: &Pose, elapsed: Duration) -> Vec<Instance> {
        let begun = Instant::now();
        for notice in self.manager.take_notices() {
            println!("[{:6.1} s] {notice}", elapsed.as_secs_f64());
            if let codebrix_hmd_tracking::controllers::ControllerNotice::Lost { hand, .. } = notice {
                self.rings[hand.index()] = None;
            }
        }
        self.frame = self.manager.snapshot(at, head);
        let now = Instant::now();
        let inputs = [0, 1].map(|i| self.frame[i].and_then(|v| v.input));
        if self.chord.update([inputs[0].as_ref(), inputs[1].as_ref()], now) {
            self.recentre_requested = true;
            self.recentre_chords += 1;
        }
        for hand in [Hand::Left, Hand::Right] {
            let i = hand.index();
            let input = self.frame[i].and_then(|v| v.input);
            if self.taps[i].update(input.as_ref(), now) {
                match self.manager.align_heading(hand, at, head) {
                    Ok(change) => {
                        println!(
                            "[{:6.1} s] {} controller: heading aligned with the head's (turned {:+.1} deg)",
                            elapsed.as_secs_f64(),
                            hand_name(hand),
                            change.to_degrees()
                        );
                        // The view was taken before the alignment.
                        self.frame = self.manager.snapshot(at, head);
                    }
                    Err(e) => println!("[{:6.1} s] {} controller: not aligned: {e}", elapsed.as_secs_f64(), hand_name(hand)),
                }
            }
            if self.rings[i].is_none() && self.frame[i].is_some_and(|v| v.pose.is_some()) {
                self.rings[i] = Some(self.manager.calibration(hand).map_or(crate::controller_model::DEFAULT_RING_RADIUS, |c| ring_radius(&c.leds)));
            }
        }
        let list = self.instances(head);
        self.update_us.push(begun.elapsed().as_secs_f64() * 1e6);
        list
    }

    /// The boxes for the current views.
    fn instances(&mut self, head: &Pose) -> Vec<Instance> {
        let mut targets = [TargetState::default(); TARGETS.len()];
        let mut list = Vec::new();
        let mut controllers = Vec::new();
        let seconds = self.started.elapsed().as_secs_f32();
        for view in self.frame.iter().flatten() {
            let i = view.hand.index();
            match view.pose {
                Some(_) if view.heading == HeadingAlignment::Parked => {
                    // Parked: drawn where it waits, pointing at nothing.
                    let ring = self.rings[i].unwrap_or(crate::controller_model::DEFAULT_RING_RADIUS);
                    controller_instances(view, None, ring, seconds, &mut controllers);
                }
                Some(pose) => {
                    let (origin, dir) = ray(pose.position, pose.orientation);
                    let hit = cast(origin, dir, &self.colliders);
                    let trigger = view.input.map_or(0.0, |input| input.trigger);
                    if let Some(t) = hit.and_then(|h| h.target) {
                        targets[t].pointed = true;
                        if trigger >= FIRE {
                            targets[t].fired = Some(view.hand);
                        }
                    }
                    let ring = self.rings[i].unwrap_or(crate::controller_model::DEFAULT_RING_RADIUS);
                    controller_instances(view, hit.as_ref(), ring, seconds, &mut controllers);
                }
                None => {
                    // Calibrating: where the hand is expected, pointing where the head looks.
                    let heading = Quat::from_rotation_y(head.orientation.to_euler(EulerRot::YXZ).0);
                    let position = self.manager.placeholder().position(Some(view.hand), head, heading);
                    calibrating_instances(view.hand, position, heading, seconds, &mut controllers);
                }
            }
        }
        for (t, (now, before)) in targets.iter().zip(&self.targets).enumerate() {
            if now.fired.is_some() && before.fired.is_none() {
                self.target_hits[t] += 1;
            }
        }
        self.targets = targets;
        list.extend(target_instances(&targets));
        list.extend(controllers);
        list
    }

    /// Turns the controllers with the head when it is recentred (`yaw` radians, the
    /// change of the head's heading).
    pub fn turn_world(&self, yaw: f32) {
        self.manager.turn_world(yaw);
    }

    /// Lines for the once-a-second status, one per hand.
    pub fn status_lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        for hand in [Hand::Left, Hand::Right] {
            let i = hand.index();
            let line = match self.frame[i] {
                None => "not connected".to_string(),
                Some(v) if v.phase == ControllerPhase::Calibrating => {
                    format!("calibrating ({:.1} s)", v.found_at.elapsed().as_secs_f64())
                }
                Some(v) => {
                    if v.heading == HeadingAlignment::Parked {
                        let line = format!(
                            "PARKED, waiting to be aligned (hold it out pointing ahead and tap menu), {}, battery {}, {:.0} Hz, held: {}",
                            v.phase.name(),
                            v.battery_percent().map_or("-".to_string(), |p| format!("{p} %")),
                            v.sample_rate_hz,
                            describe_input(&v.input.unwrap_or_default())
                        );
                        lines.push(format!("           {} controller: {line}", hand_name(hand)));
                        continue;
                    }
                    let mut s = format!(
                        "{}, battery {}, {:.0} Hz",
                        v.phase.name(),
                        v.battery_percent().map_or("-".to_string(), |p| format!("{p} %")),
                        v.sample_rate_hz
                    );
                    if let Some(p) = v.pose {
                        let (yaw, pitch, roll) = p.orientation.to_euler(EulerRot::YXZ);
                        s += &format!(
                            ", yaw {:+.1} pitch {:+.1} roll {:+.1} deg, heading {}{}, position {}",
                            yaw.to_degrees(),
                            pitch.to_degrees(),
                            roll.to_degrees(),
                            v.heading.name(),
                            v.aligned_at.map_or(String::new(), |a| format!(" {:.0} s ago", a.elapsed().as_secs_f64())),
                            if p.position_tracked { "tracked" } else { "stand-in" }
                        );
                    }
                    s += &format!(", held: {}", describe_input(&v.input.unwrap_or_default()));
                    s
                }
            };
            lines.push(format!("           {} controller: {line}", hand_name(hand)));
        }
        if let Some(optics) = &self.optics {
            lines.extend(optics.status_line().lines().map(String::from));
        }
        lines
    }

    /// Stops the controllers and prints the summary lines.
    pub fn finish(self) {
        let targets = self.target_hits;
        let mut times = self.update_us.clone();
        let summary = self.manager.stop();
        for hand in [Hand::Left, Hand::Right] {
            println!("  {} controller: {}", hand_name(hand), describe_summary(&summary[hand.index()]));
        }
        if let Some(optics) = &self.optics {
            print_optics_summary(optics);
        }
        if let Some(raw) = &self.raw {
            match raw.finish() {
                Some(Ok(lines)) => println!("  controllers' raw reports: {lines} lines written"),
                Some(Err(e)) => println!("  controllers' raw reports: writing failed: {e}"),
                None => {}
            }
        }
        println!("  recentres by both Windows buttons: {}", self.recentre_chords);
        println!(
            "  targets lit with the trigger (left to right): {}",
            targets.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(", ")
        );
        if !times.is_empty() {
            times.sort_by(f64::total_cmp);
            println!(
                "  controller update on the render thread: mean {:.0} us, p99 {:.0} us, max {:.0} us per frame",
                times.iter().sum::<f64>() / times.len() as f64,
                times[(times.len() * 99 / 100).min(times.len() - 1)],
                times[times.len() - 1]
            );
        }
    }
}

/// The LED tracking's summary lines.
pub fn print_optics_summary(optics: &ControllerPositionTracker) {
    for line in optics.summary_lines() {
        println!("{line}");
    }
}

fn describe_summary(s: &HandSummary) -> String {
    if s.connections == 0 {
        return "none connected".to_string();
    }
    format!(
        "{} connection(s), {} calibrated, {} lost, {} failed to start, {} heading alignment(s), {} samples over {:.1} s tracked ({:.0}/s){}",
        s.connections,
        s.calibrations,
        s.losses,
        s.open_failures,
        s.alignments,
        s.samples,
        s.tracked.as_secs_f64(),
        s.samples as f64 / s.tracked.as_secs_f64().max(1e-9),
        s.name.as_ref().map_or(String::new(), |n| format!("; last: {n}"))
    )
}

/// The heading change of the head when it was recentred: `before` and `after` are its
/// orientation for the same moment just before and just after.
pub fn recentre_turn(before: Quat, after: Quat) -> f32 {
    let yaw = |q: Quat| q.to_euler(EulerRot::YXZ).0;
    let d = yaw(after) - yaw(before);
    (d + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

// ---- scripted controllers for the headset self-test ------------------------------------

/// Two scripted controllers for the headset self-test (`--selftest`), on the self-test's
/// clock: both appear at 0.3 s, calibrate for 1 s, are aligned by a menu tap at 1.8 s
/// (while the head and they point north), then follow the head's turns held 25 degrees
/// down, cycling their inputs every 2 s so that the captures show different inputs.
pub fn selftest_source(start: Instant, head_yaw_degrees: fn(f64) -> f64) -> SyntheticControllerSource {
    let spec = |hand: Hand, name: &str| {
        let mut s = SyntheticControllerSpec::new(Some(hand), name);
        s.present = vec![(0.3, f64::INFINITY)];
        s.calibration_time = Duration::from_secs(1);
        s.orientation = Arc::new(move |t| {
            // A slow sway once the heading has been aligned (at 1.8 to 2.0 s).
            let sway = 4.0 * (t * 1.3 + f64::from(hand.side())).sin() * (t - 2.2).clamp(0.0, 1.0);
            Quat::from_rotation_y((head_yaw_degrees(t) + sway * f64::from(hand.side())).to_radians() as f32)
                * Quat::from_rotation_x(-25f32.to_radians())
        });
        s.input = Arc::new(move |t| {
            let mut input = cycle_input(hand, t);
            if (1.8..2.0).contains(&t) {
                input.buttons.insert(ControllerButton::Menu);
            }
            input
        });
        s.battery_raw = if hand == Hand::Left { 230 } else { 120 };
        s
    };
    SyntheticControllerSource::new(start, vec![spec(Hand::Left, "scripted left"), spec(Hand::Right, "scripted right")])
}

/// Inputs that change every 2 s (from 2 s on), different for the two hands.
fn cycle_input(hand: Hand, t: f64) -> ControllerInput {
    if t < 2.0 {
        return ControllerInput::default();
    }
    let step = ((t - 2.0) / 2.0) as usize + if hand == Hand::Left { 0 } else { 3 };
    let pressed = |b: ControllerButton| ButtonSet::EMPTY.with(b, true);
    match step % 6 {
        0 => ControllerInput { trigger: 1.0, ..Default::default() },
        1 => ControllerInput { buttons: pressed(ControllerButton::Grip), thumbstick: Vec2::new(1.0, 0.0), ..Default::default() },
        2 => ControllerInput {
            buttons: pressed(ControllerButton::TrackpadTouch),
            trackpad: Some(Vec2::new(-0.6, 0.6)),
            ..Default::default()
        },
        3 => ControllerInput {
            buttons: pressed(ControllerButton::ThumbstickClick).with(ControllerButton::System, true),
            thumbstick: Vec2::new(0.0, 1.0),
            trigger: 0.5,
            ..Default::default()
        },
        4 => ControllerInput {
            buttons: pressed(ControllerButton::TrackpadTouch).with(ControllerButton::TrackpadClick, true),
            trackpad: Some(Vec2::new(0.5, -0.5)),
            ..Default::default()
        },
        _ => ControllerInput { trigger: 0.3, ..Default::default() },
    }
}

/// The head pose the demo renders with: `orientation` at the eyes' height plus the
/// tracked `position`.
pub fn head_pose(orientation: Quat, position: Vec3) -> Pose {
    Pose::new(orientation, Vec3::new(0.0, crate::scene::EYE_HEIGHT, 0.0) + position)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_backwards_controller_is_parked_and_one_bouncy_menu_tap_aligns_it_once() {
        // Connected while pointing backwards (a case seen live), held out pointing ahead
        // from 0.6 s; menu pressed from 1.0 to 1.25 s with the report showing it up for
        // 40 ms in between (a bouncing button contact, seen live as two "heading aligned").
        let mut spec = SyntheticControllerSpec::new(Some(Hand::Left), "backwards");
        spec.calibration_time = Duration::from_millis(50);
        spec.orientation = Arc::new(|t| {
            let yaw = if t < 0.6 { 180f32 } else { 0.0 };
            Quat::from_rotation_y(yaw.to_radians()) * Quat::from_rotation_x(-0.1)
        });
        spec.input = Arc::new(|t| {
            let pressed = (1.0..1.25).contains(&t) && !(1.1..1.14).contains(&t);
            ControllerInput { buttons: ButtonSet::EMPTY.with(ControllerButton::Menu, pressed), ..Default::default() }
        });
        let start = Instant::now();
        let mut c = Controllers::start(Arc::new(SyntheticControllerSource::new(start, vec![spec]))).unwrap();
        let head = head_pose(Quat::IDENTITY, Vec3::ZERO);
        let mut parked_seen = false;
        while start.elapsed() < Duration::from_millis(1700) {
            let now = Instant::now();
            c.update(now, &head, start.elapsed());
            if let Some(v) = c.frame[0]
                && v.pose.is_some()
                && start.elapsed() < Duration::from_millis(950)
            {
                assert_eq!(v.heading, HeadingAlignment::Parked);
                let p = v.pose.unwrap().position - head.position;
                assert!(p.z < -0.3 && p.x < -0.1, "parked at {p}");
                parked_seen = true;
            }
            std::thread::sleep(Duration::from_millis(11));
        }
        assert!(parked_seen);
        let v = c.frame[0].unwrap();
        assert_eq!(v.heading, HeadingAlignment::Aligned);
        let forward = v.pose.unwrap().orientation * Vec3::NEG_Z;
        assert!(forward.z < -0.95, "points ahead after the tap: {forward}");
        assert_eq!(c.manager.summary()[0].alignments, 1);
    }

    #[test]
    fn both_windows_buttons_ask_for_one_recentre_and_one_alone_does_nothing() {
        // Left Windows alone from 0.5 to 0.7 s; both from 1.0 to 1.3 s.
        let spec = |hand: Hand| {
            let mut s = SyntheticControllerSpec::new(Some(hand), "c");
            s.calibration_time = Duration::from_millis(20);
            s.input = Arc::new(move |t| {
                let alone = hand == Hand::Left && (0.5..0.7).contains(&t);
                let both = (1.0..1.3).contains(&t);
                ControllerInput { buttons: ButtonSet::EMPTY.with(ControllerButton::System, alone || both), ..Default::default() }
            });
            s
        };
        let start = Instant::now();
        let mut c = Controllers::start(Arc::new(SyntheticControllerSource::new(start, vec![spec(Hand::Left), spec(Hand::Right)]))).unwrap();
        let head = head_pose(Quat::IDENTITY, Vec3::ZERO);
        let mut requests = Vec::new();
        while start.elapsed() < Duration::from_millis(1700) {
            c.update(Instant::now(), &head, start.elapsed());
            if c.take_recentre_request() {
                requests.push(start.elapsed().as_secs_f64());
            }
            std::thread::sleep(Duration::from_millis(11));
        }
        assert_eq!(requests.len(), 1, "{requests:?}");
        assert!(requests[0] > 1.3 && requests[0] < 1.6, "{requests:?}");
    }

    #[test]
    fn raw_reports_are_written_in_the_tool_s_format() {
        let dir = std::env::temp_dir().join(format!("hmd-demo-raw-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("session-controllers.txt");
        let writer = RawReportWriter::create(&path).unwrap();
        writer.write("# Left = /dev/hidraw7 045e:065d \"Motion controller - Left\"".into());
        let report = codebrix_hmd_wmr::controller::RawControllerReport {
            host_ns: 41995956252452,
            direction: codebrix_hmd_wmr::controller::RawDirection::FromDevice,
            bytes: vec![0x01, 0x00, 0x51],
        };
        writer.write(codebrix_hmd_wmr::controller::raw_report_line(&report, "Left"));
        assert_eq!(writer.finish().unwrap().unwrap(), 2);
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.lines().next(), Some(codebrix_hmd_wmr::controller::RAW_REPORTS_HEADER));
        assert_eq!(text.lines().nth(2), Some("41995956252452  Left in 3 01 00 51"));
        // An existing file is never overwritten.
        assert!(RawReportWriter::create(&path).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn recentring_turns_by_the_heading_change() {
        let before = Quat::from_rotation_y(1.2) * Quat::from_rotation_x(0.3);
        let after = Quat::from_rotation_x(0.3);
        assert!((recentre_turn(before, after) + 1.2).abs() < 1e-5);
        // Across the +-180 degree seam the short way round is taken.
        let before = Quat::from_rotation_y(3.0);
        let after = Quat::from_rotation_y(-3.0);
        assert!((recentre_turn(before, after) - (std::f32::consts::TAU - 6.0)).abs() < 1e-4);
    }

    #[test]
    fn the_scripted_inputs_differ_between_steps_and_hands() {
        let mut seen = Vec::new();
        for k in 0..6 {
            let t = 2.5 + 2.0 * k as f64;
            let l = cycle_input(Hand::Left, t);
            assert_ne!(l, cycle_input(Hand::Right, t));
            assert!(!seen.contains(&l));
            seen.push(l);
        }
        assert_eq!(cycle_input(Hand::Left, 1.0), ControllerInput::default());
    }
}
