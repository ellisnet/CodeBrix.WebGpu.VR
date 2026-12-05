//! The motion controllers, as the runtime uses them: the only module that touches
//! `codebrix-hmd-tracking`'s controller API, so that following changes to it means changing this
//! file only.
//!
//! [`Controllers`] owns the [`ControllerManager`], turns its per-frame views into
//! [`HandInput`]s (room coordinates) and runs the menu button's tap/hold detector
//! ([`MenuButton`]): a tap aligns that controller (unless the application captures taps),
//! a hold goes to the application.
//!
//! A controller's rotation comes from its own motion sensor, so its heading drifts and is
//! unknown at first: a newly found controller is shown PARKED in front of the viewer until
//! its menu button is tapped. This follows the menu button alignment rule (explained in
//! `codebrix_hmd_tracking::controllers`): without LED tracking the tap aligns the
//! controller's heading with the head's; with LED tracking the tap counts only when the
//! cameras see the controller held where its parked picture is shown, and the heading is
//! then by default taken from that camera measurement. The cameras never un-park a
//! controller by themselves (the manager runs with its default configuration:
//! `ControllerManagerConfig::optical_heading`, the optional optical heading, stays off).
//! With LED tracking, an active controller's heading is also set from the cameras when the
//! wearer holds it still at its alignment place (HOLD TO STRAIGHTEN) and when it comes back
//! into view clearly off after being missing for a while (STRAIGHTEN ON RETURN), both
//! switched by `crate::RuntimeArgs`. Positions come from the LED tracking
//! (`codebrix_hmd_tracking::controller_position`, plugged in by `crate::live` when the
//! application asks for it) and otherwise from stand-in models.
//!
//! The device, as far as this file needs it: the controllers of this family are Bluetooth
//! devices, paired with the computer beforehand and reached through their hidraw nodes,
//! recognised by the vendor and product ids the headset profile's `controllers` section
//! lists (so a sibling model's controllers need a profile entry, not code here). OBSERVED
//! with the Odyssey's controllers: a controller connects only when it is switched on with
//! a short press of its Windows button (a connect started from the computer times out), a
//! long hold of that button switches it off, and after connecting it spends a few seconds
//! reading its calibration before it has a pose ([`HandStatus::Calibrating`]). Its own motion sensor sends about 200 samples a second.
//!
//! Coordinates: [`HandInput::pose_room`] is the controller's pose in ROOM coordinates, the
//! crate-wide convention of `codebrix_hmd_core` (+X right, +Y up, -Z forward; the room's
//! heading and floor are set by the last recentre), at the frame's display time; the
//! application's play space turns them into world coordinates.
//!
//! Neighbours: the Bluetooth/hidraw driver is `codebrix_hmd_wmr::controller`; the manager
//! (its own thread, which finds, opens, calibrates and reads the controllers), the heading
//! alignment and the stand-in positions are in `codebrix_hmd_tracking::controllers`; the
//! LEDs' sync with the cameras is `codebrix_hmd_tracking::led_sync`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use codebrix_hmd_core::glam::Vec2;
use codebrix_hmd_core::{Controller, ControllerButton, Hand, HmdError, HmdResult, Pose};
use codebrix_hmd_tracking::controllers::{
    ControllerCandidate, ControllerManager, ControllerManagerConfig, ControllerNotice, ControllerPhase,
    ControllerSource, ControllerView, HandSummary, HeadingAlignment, hand_name,
};
use codebrix_hmd_profile::HeadsetProfile;
use codebrix_hmd_wmr::controller::{FoundController, WmrController, find_controllers};

use crate::input::{HandInput, HandStatus, MenuButton, MenuDecision, MenuSignal, RuntimeEvent};

/// The Windows Mixed Reality controllers paired over Bluetooth, found through hidraw by
/// the identifiers their headset profile accepts.
pub struct WmrControllerSource {
    /// The headset profile (its `controllers` section).
    profile: Arc<HeadsetProfile>,
    /// What the last listing found, by key (the hidraw device node).
    found: Mutex<HashMap<String, FoundController>>,
    /// The LEDs' sync with the cameras' short frames, handed to every controller opened
    /// (a controller that dropped off and is adopted again gets it again: its driver
    /// resets the controller's clock and starts the timesyncs afresh).
    led_sync: Option<Arc<codebrix_hmd_tracking::led_sync::LedSync>>,
    /// With `--record`: the report file and the calibration files (left, right).
    recording: Option<(Arc<crate::record::RawReportFile>, [std::path::PathBuf; 2])>,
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
                let candidate = ControllerCandidate { key: key.clone(), hand: f.hand, name: format!("{} on {}", f.device.name, key) };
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
        if let (Some((raw, calibration)), Some(hand)) = (&self.recording, found.hand) {
            let label = crate::record::RecordedController::label_of(hand);
            let d = &found.device;
            raw.write(format!("# {label} = {} {:04x}:{:04x} \"{}\"", d.node.display(), d.vendor_id, d.product_id, d.name));
            controller.keep_raw_reports(true);
            return Ok(Box::new(crate::record::RecordedController { inner: controller, label, raw: Arc::clone(raw), calibration: calibration[hand.index()].clone(), link: Default::default() }));
        }
        Ok(Box::new(controller))
    }
}

/// The start-up text about the controllers.
pub const START_TEXT: &str = "\
controllers: switch each one on with a short press of its Windows button. After a few
             seconds of reading its calibration it is PARKED: it hovers in front of you
             and does not follow your hand. Hold it out pointing straight ahead, where you
             look, and TAP the menu button (the small raised one) once: from then on it
             follows your hand. With LED tracking on, hold it where its parked picture
             hovers, pointing as the picture does: the tap counts only when the cameras
             see it there. (A long HOLD of the menu button is not a tap: applications
             use it for their menu.) To recentre (straight ahead, and your position as
             the centre), press BOTH controllers' Windows buttons together briefly (a long
             hold of a Windows button switches that controller off); recentring keeps the
             controllers lined up.";

/// The input of one controller view (`None`: no controller) with the menu signal given.
pub fn hand_input(hand: Hand, view: Option<&ControllerView>, menu: MenuSignal) -> HandInput {
    let Some(v) = view else {
        return HandInput { menu, ..HandInput::absent(hand) };
    };
    let input = v.input.unwrap_or_default();
    let status = match (v.pose, v.heading) {
        (None, _) => HandStatus::Calibrating,
        (Some(_), HeadingAlignment::Parked | HeadingAlignment::Unknown) => HandStatus::Parked,
        (Some(_), _) => HandStatus::Ready,
    };
    HandInput {
        hand,
        status,
        pose_room: v.pose.map(|p| Pose::new(p.orientation, p.position)),
        position_tracked: v.pose.is_some_and(|p| p.position_tracked),
        trigger: input.trigger,
        grip: input.grip.unwrap_or(if input.buttons.contains(ControllerButton::Grip) { 1.0 } else { 0.0 }),
        thumbstick: if v.phase == ControllerPhase::Silent { Vec2::ZERO } else { input.thumbstick },
        trackpad: if v.phase == ControllerPhase::Silent { None } else { input.trackpad },
        buttons: input.buttons,
        menu,
        tap_ready: v.tap_ready,
        ghost: v.ghost.filter(|_| status == HandStatus::Parked).map(|g| (Pose::new(g.orientation, g.position), g.fade)),
        silent: v.phase == ControllerPhase::Silent,
        battery_percent: v.battery_percent(),
    }
}

/// The controllers in a running application.
pub struct Controllers {
    manager: ControllerManager,
    menus: [MenuButton; 2],
    /// Per hand: the battery readings of the last minute (time, percent): the reading falls
    /// with the LED load, so the highest of them is printed beside the newest
    /// (`codebrix_hmd_wmr::controller::protocol::OgInputReport::battery_level`).
    battery: [std::collections::VecDeque<(f64, u8)>; 2],
    /// Per hand: menu-button presses are ignored until the button has been seen released
    /// (after a REALIGN: a press that began before it must not become the aligning tap).
    wait_release: [bool; 2],
    views: [Option<ControllerView>; 2],
    start: Instant,
}

impl Controllers {
    /// Starts watching the real controllers the headset `profile` accepts.
    pub fn start_real(profile: Arc<HeadsetProfile>) -> HmdResult<Self> {
        Self::start_real_with_led_sync(profile, None)
    }

    /// Starts watching the real controllers the headset `profile` accepts, their LEDs
    /// synchronised with the cameras' short frames by `led_sync` (from the head tracker,
    /// when LED tracking uses them).
    pub fn start_real_with_led_sync(profile: Arc<HeadsetProfile>, led_sync: Option<Arc<codebrix_hmd_tracking::led_sync::LedSync>>) -> HmdResult<Self> {
        Self::start(Arc::new(WmrControllerSource { profile, found: Default::default(), led_sync, recording: None }))
    }

    /// As [`start_real_with_led_sync`](Self::start_real_with_led_sync), every report
    /// written to `raw` and the calibrations saved to `calibration` (left, right).
    pub fn start_real_recording(
        profile: Arc<HeadsetProfile>,
        led_sync: Option<Arc<codebrix_hmd_tracking::led_sync::LedSync>>,
        raw: Arc<crate::record::RawReportFile>,
        calibration: [std::path::PathBuf; 2],
    ) -> HmdResult<Self> {
        Self::start(Arc::new(WmrControllerSource { profile, found: Default::default(), led_sync, recording: Some((raw, calibration)) }))
    }

    /// Starts watching `source` (the real controllers or synthetic ones).
    pub fn start(source: Arc<dyn ControllerSource>) -> HmdResult<Self> {
        // The controllers' LED release lines (when a controller is dropped, and when the
        // session closes) go where the runtime's own lines go, and are printed as well.
        codebrix_hmd_wmr::controller::release::set_release_reporter(Some(Arc::new(crate::session_log::say_everywhere)));
        let manager = ControllerManager::start(source, ControllerManagerConfig::default())?;
        Ok(Self { manager, menus: [MenuButton::default(); 2], wait_release: [false; 2], battery: Default::default(), views: [None, None], start: Instant::now() })
    }

    /// The manager (for example to plug in the LED tracking as position source and motion
    /// sink, as `crate::live` does: hands then carry tracked positions with no other change).
    pub fn manager(&self) -> &ControllerManager {
        &self.manager
    }

    /// Both hands for a frame whose light leaves the panel at `at`, with the head at
    /// `head_room` (room coordinates). Menu taps align the tapped controller unless
    /// `capture_taps`; what happened is added to `events`.
    pub fn update(&mut self, at: Instant, head_room: &Pose, capture_taps: bool, events: &mut Vec<RuntimeEvent>) -> [HandInput; 2] {
        for notice in self.manager.take_notices() {
            events.push(RuntimeEvent::ControllerNotice(notice.to_string()));
            match notice {
                ControllerNotice::Straightened { hand, turned } => events.push(RuntimeEvent::Straightened(hand, turned)),
                ControllerNotice::StraightenedOnReturn { hand, turned, .. } => events.push(RuntimeEvent::StraightenedOnReturn(hand, turned)),
                _ => {}
            }
            if let ControllerNotice::Lost { hand, .. } = notice {
                self.menus[hand.index()] = MenuButton::default();
            }
        }
        let time = self.start.elapsed().as_secs_f64();
        self.views = self.manager.snapshot(at, head_room);
        for (i, v) in self.views.iter().enumerate() {
            let window = &mut self.battery[i];
            match v.and_then(|v| v.battery_percent()) {
                Some(p) => {
                    if window.back().is_none_or(|(t, _)| time - t >= 0.5) {
                        window.push_back((time, p));
                    }
                }
                None => window.clear(),
            }
            while window.front().is_some_and(|(t, _)| time - t > 60.0) {
                window.pop_front();
            }
        }
        let mut out = [HandInput::absent(Hand::Left), HandInput::absent(Hand::Right)];
        for hand in [Hand::Left, Hand::Right] {
            let i = hand.index();
            let mut held = self.views[i].and_then(|v| v.input).map(|input| input.buttons.contains(ControllerButton::Menu));
            if self.wait_release[i] {
                if held == Some(true) {
                    held = Some(false);
                } else {
                    self.wait_release[i] = false;
                }
            }
            let decision: MenuDecision = self.menus[i].update(held, time);
            let mut signal = MenuSignal { hold_progress: decision.hold_progress, hold_completed: decision.hold_completed, tap: false };
            if decision.tap {
                if capture_taps {
                    signal.tap = true;
                } else {
                    match self.manager.align_heading(hand, at, head_room) {
                        Ok(turn) => {
                            events.push(RuntimeEvent::ControllerNotice(format!(
                                "{} controller: menu tap accepted, heading turned {:+.1} deg",
                                codebrix_hmd_tracking::controllers::hand_name(hand),
                                turn.to_degrees()
                            )));
                            events.push(RuntimeEvent::Aligned(hand));
                            self.views = self.manager.snapshot(at, head_room);
                        }
                        Err(codebrix_hmd_tracking::controllers::AlignError::Refused(r)) => events.push(RuntimeEvent::TapRefused(hand, r.hint().to_string(), r.to_string())),
                        Err(e) => events.push(RuntimeEvent::AlignFailed(hand, e.to_string())),
                    }
                }
            }
            out[i] = hand_input(hand, self.views[i].as_ref(), signal);
        }
        // Positions after a possible alignment.
        for hand in [Hand::Left, Hand::Right] {
            let i = hand.index();
            let menu = out[i].menu;
            out[i] = hand_input(hand, self.views[i].as_ref(), menu);
        }
        out
    }

    /// Parks both controllers again (REALIGN): each waits for its own menu tap, judged and
    /// aligned as at the start. A menu button held at this moment counts only after it has
    /// been released (the press that chose REALIGN, or any other, is not a tap); its tap
    /// and hold detection start afresh. Returns the hands parked.
    pub fn realign(&mut self) -> Vec<Hand> {
        let mut parked = Vec::new();
        for hand in [Hand::Left, Hand::Right] {
            self.menus[hand.index()] = MenuButton::default();
            self.wait_release[hand.index()] = true;
            if self.manager.park(hand) {
                parked.push(hand);
            }
        }
        parked
    }

    /// Turns the controllers with the head when it is recentred (`yaw` radians, the change
    /// of the head's heading), so that they stay aligned.
    pub fn turn_world(&self, yaw: f32) {
        self.manager.turn_world(yaw);
    }

    /// Lines for the once-a-second status, one per hand.
    pub fn status_lines(&self) -> Vec<String> {
        [Hand::Left, Hand::Right]
            .iter()
            .map(|&hand| {
                let line = match self.views[hand.index()] {
                    None => "not connected".to_string(),
                    Some(v) if v.pose.is_none() => format!("calibrating ({:.1} s)", v.found_at.elapsed().as_secs_f64()),
                    Some(v) => format!(
                        "{}, heading {}, battery {}, position {}, trigger {:.2}, stick ({:+.2}, {:+.2})",
                        v.phase.name(),
                        v.heading.name(),
                        v.battery_percent().map_or("-".to_string(), |p| {
                            let high = self.battery[hand.index()].iter().map(|b| b.1).max().unwrap_or(p).max(p);
                            format!("{p} % now, {high} % highest in the last minute (the reading falls with the LED load)")
                        }),
                        if v.pose.is_some_and(|p| p.position_tracked) { "tracked" } else { "stand-in" },
                        v.input.map_or(0.0, |i| i.trigger),
                        v.input.map_or(0.0, |i| i.thumbstick.x),
                        v.input.map_or(0.0, |i| i.thumbstick.y),
                    ),
                };
                format!("           {} controller: {line}", hand_name(hand))
            })
            .collect()
    }

    /// Stops the controllers; returns the summary lines.
    pub fn finish(self) -> Vec<String> {
        let summary = self.manager.stop();
        [Hand::Left, Hand::Right].iter().map(|&h| format!("  {} controller: {}", hand_name(h), describe(&summary[h.index()]))).collect()
    }
}

fn describe(s: &HandSummary) -> String {
    if s.connections == 0 {
        return "none connected".to_string();
    }
    format!(
        "{} connection(s), {} calibrated, {} lost, {} heading alignment(s), {} menu tap(s) refused, {} straightened by holding, {} straightened on return, {:.1} s tracked",
        s.connections,
        s.calibrations,
        s.losses,
        s.alignments,
        s.refused_taps,
        s.straightened,
        s.straightened_on_return,
        s.tracked.as_secs_f64()
    )
}

/// The heading change of the head when it was recentred: `before` and `after` are its
/// orientation for the same moment just before and just after.
pub fn recentre_turn(before: codebrix_hmd_core::glam::Quat, after: codebrix_hmd_core::glam::Quat) -> f32 {
    crate::playspace::wrap_angle(crate::playspace::heading_of(after) - crate::playspace::heading_of(before))
}

#[cfg(test)]
mod tests {
    use super::*;
    use codebrix_hmd_core::glam::{Quat, Vec3};
    use codebrix_hmd_core::{ButtonSet, ControllerInput};
    use codebrix_hmd_tracking::synthetic_controllers::{SyntheticControllerSource, SyntheticControllerSpec};
    use std::time::Duration;

    /// A parked controller's ghost reaches the application only as `HandInput::ghost`
    /// (for drawing): its pose stays the parked one, nothing about its input changes, and
    /// an active controller has none.
    #[test]
    fn a_ghost_is_handed_on_for_drawing_only() {
        use codebrix_hmd_core::ControllerPose;
        use codebrix_hmd_tracking::controllers::{ControllerPhase, GhostPose, HeadingAlignment};
        let parked_pose = ControllerPose { orientation: Quat::IDENTITY, position: Vec3::new(0.22, 1.4, -0.5), position_tracked: false, angular_velocity: Vec3::ZERO };
        let mut view = ControllerView {
            hand: Hand::Right,
            phase: ControllerPhase::Tracking,
            found_at: std::time::Instant::now(),
            pose: Some(parked_pose),
            heading: HeadingAlignment::Parked,
            aligned_at: None,
            input: Some(ControllerInput::default()),
            battery: None,
            sample_rate_hz: 200.0,
            samples: 10,
            ghost: Some(GhostPose { position: Vec3::new(0.1, 1.0, -0.3), orientation: Quat::from_rotation_y(0.5), fade: 0.8 }),
            tap_ready: false,
        };
        let input = hand_input(Hand::Right, Some(&view), MenuSignal::default());
        assert_eq!(input.status, HandStatus::Parked);
        assert_eq!(input.pose_room.unwrap().position, parked_pose.position);
        assert!(!input.position_tracked);
        assert_eq!(input.ghost.map(|(p, f)| (p.position, f)), Some((Vec3::new(0.1, 1.0, -0.3), 0.8)));
        view.heading = HeadingAlignment::Aligned;
        assert!(hand_input(Hand::Right, Some(&view), MenuSignal::default()).ghost.is_none());
    }

    #[test]
    fn a_menu_tap_aligns_and_a_menu_hold_does_not() {
        // The right controller points 90 degrees left while the head looks ahead; the menu
        // is tapped at 1.6 s (aligns it: the manager finds controllers within about a
        // second), then held from 2.4 s to 5.0 s (must not align it again although it then
        // points the other way).
        let mut spec = SyntheticControllerSpec::new(Some(Hand::Right), "scripted right");
        spec.calibration_time = Duration::from_millis(50);
        spec.orientation = Arc::new(|t| Quat::from_rotation_y(if t < 2.0 { 1.5 } else { -1.0 }));
        spec.input = Arc::new(|t| {
            let pressed = (1.6..1.8).contains(&t) || (2.4..5.0).contains(&t);
            ControllerInput { buttons: ButtonSet::EMPTY.with(ControllerButton::Menu, pressed), trigger: 0.8, ..Default::default() }
        });
        let start = Instant::now();
        let mut c = Controllers::start(Arc::new(SyntheticControllerSource::new(start, vec![spec]))).unwrap();
        let head = Pose::new(Quat::IDENTITY, Vec3::ZERO);
        let mut aligned = 0;
        let mut parked_seen = false;
        let mut hold_completed = 0;
        let mut progress_seen = false;
        while start.elapsed() < Duration::from_millis(5400) {
            let mut events = Vec::new();
            let hands = c.update(Instant::now(), &head, false, &mut events);
            aligned += events.iter().filter(|e| matches!(e, RuntimeEvent::Aligned(Hand::Right))).count();
            let r = hands[Hand::Right.index()];
            parked_seen |= r.status == HandStatus::Parked;
            hold_completed += usize::from(r.menu.hold_completed);
            progress_seen |= r.menu.hold_progress.is_some();
            if r.status != HandStatus::Absent && r.status != HandStatus::Calibrating {
                assert!((r.trigger - 0.8).abs() < 1e-6);
            }
            std::thread::sleep(Duration::from_millis(11));
        }
        assert!(parked_seen);
        assert_eq!(aligned, 1, "the tap aligns once; the hold does not");
        assert_eq!(hold_completed, 1);
        assert!(progress_seen);
        let hands = c.update(Instant::now(), &head, false, &mut Vec::new());
        assert_eq!(hands[1].status, HandStatus::Ready);
        assert!(!hands[1].position_tracked);
        c.finish();
    }
}
