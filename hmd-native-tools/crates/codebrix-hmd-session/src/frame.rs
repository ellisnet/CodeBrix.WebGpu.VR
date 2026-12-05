//! The published frame: one snapshot of the input per frame, for the application.
//!
//! The frame loop publishes a [`FrameSnapshot`] after each frame's update
//! ([`FramePublisher::publish`]); callers copy the newest ([`FramePublisher::latest`]) or wait
//! for a newer one ([`FramePublisher::wait`]). Publishing takes a short lock for the copy of
//! a few hundred bytes, so a slow reader never holds the frame loop up, and the frame loop
//! never waits for a reader: a reader that falls behind simply sees the newest frame
//! (frames between are not queued; events are, in the event queue).

use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use codebrix_hmd_runtime::codebrix_hmd_core::glam::{Vec2, Vec3};
use codebrix_hmd_runtime::codebrix_hmd_core::{ButtonSet, ControllerButton, Pose};
use codebrix_hmd_runtime::{HandInput, HandStatus, LocomotionStep, PlaySpace};

/// One controller in a [`FrameSnapshot`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HandSnapshot {
    /// 0 absent, 1 calibrating, 2 parked, 3 ready.
    pub status: u32,
    /// It has a pose (parked: its parking place; ready: the hand's).
    pub pose_valid: bool,
    /// Its position is measured (not the stand-in elbow model).
    pub position_tracked: bool,
    /// Connected, but its reports have stopped arriving.
    pub silent: bool,
    /// A finger rests on the trackpad.
    pub trackpad_touched: bool,
    /// Its pose, room coordinates (identity when it has none).
    pub pose_room: Pose,
    /// Its pose, world coordinates.
    pub pose_world: Pose,
    /// Trigger, 0 to 1.
    pub trigger: f32,
    /// Grip, 0 to 1.
    pub grip: f32,
    /// Thumbstick: x right, y forward, -1 to 1.
    pub thumbstick: Vec2,
    /// Trackpad, -1 to 1 (zero while untouched).
    pub trackpad: Vec2,
    /// Buttons held: bit 0 Menu, 1 System, 2 Grip, 3 ThumbstickClick, 4 TrackpadClick,
    /// 5 TrackpadTouch, 6 Pairing.
    pub buttons: u32,
    /// The menu button's hold progress past a tap (0 to 1), else -1.
    pub menu_hold_progress: f32,
    /// The battery reading in percent, -1 unknown.
    pub battery_percent: i32,
}

impl Default for HandSnapshot {
    /// An absent controller.
    fn default() -> Self {
        Self {
            status: 0,
            pose_valid: false,
            position_tracked: false,
            silent: false,
            trackpad_touched: false,
            pose_room: Pose::IDENTITY,
            pose_world: Pose::IDENTITY,
            trigger: 0.0,
            grip: 0.0,
            thumbstick: Vec2::ZERO,
            trackpad: Vec2::ZERO,
            buttons: 0,
            menu_hold_progress: -1.0,
            battery_percent: -1,
        }
    }
}

/// The button bits of a [`ButtonSet`] (see [`HandSnapshot::buttons`]).
pub fn button_bits(set: ButtonSet) -> u32 {
    ControllerButton::ALL.iter().enumerate().filter(|(_, b)| set.contains(**b)).fold(0, |bits, (i, _)| bits | (1 << i))
}

/// The [`ButtonSet`] of button bits.
pub fn button_set(bits: u32) -> ButtonSet {
    ControllerButton::ALL.iter().enumerate().fold(ButtonSet::EMPTY, |set, (i, b)| set.with(*b, bits & (1 << i) != 0))
}

impl HandSnapshot {
    /// The snapshot of a hand's input, with `space` for its world pose.
    pub fn of(h: &HandInput, space: &PlaySpace) -> Self {
        let status = match h.status {
            HandStatus::Absent => 0,
            HandStatus::Calibrating => 1,
            HandStatus::Parked => 2,
            HandStatus::Ready => 3,
        };
        let pose = h.pose_room.filter(|_| matches!(h.status, HandStatus::Parked | HandStatus::Ready));
        Self {
            status,
            pose_valid: pose.is_some(),
            position_tracked: h.position_tracked,
            silent: h.silent,
            trackpad_touched: h.trackpad.is_some(),
            pose_room: pose.unwrap_or(Pose::IDENTITY),
            pose_world: pose.map_or(Pose::IDENTITY, |p| space.pose_to_world(&p)),
            trigger: h.trigger,
            grip: h.grip,
            thumbstick: h.thumbstick,
            trackpad: h.trackpad.unwrap_or(Vec2::ZERO),
            buttons: button_bits(h.buttons),
            menu_hold_progress: h.menu.hold_progress.unwrap_or(-1.0),
            battery_percent: h.battery_percent.map_or(-1, i32::from),
        }
    }
}

/// Everything the application gets for one frame (`CbhmdFrame`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameSnapshot {
    /// Frame number (1 for the first).
    pub frame: u64,
    /// Seconds since the session opened (headless: simulated).
    pub time: f64,
    /// Seconds since the previous frame, at most 0.1 (0 for the first).
    pub dt: f32,
    /// The eye resolution scale.
    pub render_scale: f32,
    /// The head pose for the frame's photon time, room coordinates.
    pub head_room: Pose,
    /// The head pose, world coordinates (after this frame's locomotion).
    pub head_world: Pose,
    /// The cameras measure the head's position.
    pub head_position_tracked: bool,
    /// The wear sensor says worn.
    pub worn: bool,
    /// The runtime's menu is open.
    pub menu_open: bool,
    /// A REALIGN is under way.
    pub realigning: bool,
    /// The session is headless.
    pub headless: bool,
    /// Both controllers.
    pub hands: [HandSnapshot; 2],
    /// The IPD dial's lens separation, millimetres (NaN until it reports).
    pub lens_separation_mm: f32,
    /// The eye separation in use, millimetres.
    pub eye_separation_mm: f32,
    /// Room to world after this frame's locomotion.
    pub play_space: PlaySpace,
    /// This frame's locomotion step.
    pub locomotion: LocomotionStep,
    /// The menu's highlighted entry (id) while open.
    pub menu_highlighted: Option<i32>,
    /// Events waiting in the queue when the frame was published.
    pub events_pending: u32,
    /// The part of each eye texture the previous frame rendered into (0 x 0: none yet, or
    /// no GPU).
    pub render_size: (u32, u32),
    /// The loading state's phase this frame ([`crate::loading::LoadingPhase`]; 0: no loading
    /// display).
    pub loading: u32,
}

impl FrameSnapshot {
    /// The world position of the head (shorthand).
    pub fn head_position(&self) -> Vec3 {
        self.head_world.position
    }
}

/// Publishes frames to readers (see the [module documentation](self)).
#[derive(Debug, Default)]
pub struct FramePublisher {
    latest: Mutex<Option<FrameSnapshot>>,
    newer: Condvar,
}

impl FramePublisher {
    /// The frame loop: this frame's snapshot.
    pub fn publish(&self, frame: FrameSnapshot) {
        *self.latest.lock().unwrap_or_else(|e| e.into_inner()) = Some(frame);
        self.newer.notify_all();
    }

    /// The newest frame (`None`: none yet).
    pub fn latest(&self) -> Option<FrameSnapshot> {
        *self.latest.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Waits until a frame newer than `after` is published, at most `timeout`; `None` on
    /// time-out. `stop` is asked while waiting (about every 50 ms): when it says so, the
    /// wait ends early with `None` (the session is closing).
    pub fn wait(&self, after: u64, timeout: Duration, stop: &dyn Fn() -> bool) -> Option<FrameSnapshot> {
        let deadline = Instant::now() + timeout;
        let mut latest = self.latest.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(f) = *latest
                && f.frame > after
            {
                return Some(f);
            }
            let now = Instant::now();
            if now >= deadline || stop() {
                return None;
            }
            let slice = (deadline - now).min(Duration::from_millis(50));
            latest = self.newer.wait_timeout(latest, slice).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn button_bits_follow_the_documented_order() {
        let set = ButtonSet::EMPTY.with(ControllerButton::Menu, true).with(ControllerButton::TrackpadTouch, true);
        assert_eq!(button_bits(set), 1 | 32);
        assert_eq!(button_set(1 | 32), set);
        assert_eq!(button_bits(button_set(0x7f)), 0x7f);
    }

    #[test]
    fn a_waiting_reader_gets_the_next_frame_or_times_out() {
        let p = std::sync::Arc::new(FramePublisher::default());
        assert!(p.wait(0, Duration::from_millis(20), &|| false).is_none());
        let q = std::sync::Arc::clone(&p);
        let t = std::thread::spawn(move || q.wait(0, Duration::from_secs(5), &|| false));
        std::thread::sleep(Duration::from_millis(30));
        let snap = FrameSnapshot {
            frame: 1,
            time: 0.0,
            dt: 0.0,
            render_scale: 1.0,
            head_room: Pose::IDENTITY,
            head_world: Pose::IDENTITY,
            head_position_tracked: false,
            worn: false,
            menu_open: false,
            realigning: false,
            headless: true,
            hands: [HandSnapshot::default(); 2],
            lens_separation_mm: f32::NAN,
            eye_separation_mm: 64.0,
            play_space: PlaySpace::new(1.6),
            locomotion: LocomotionStep::default(),
            menu_highlighted: None,
            events_pending: 0,
            render_size: (0, 0),
            loading: 0,
        };
        p.publish(snap);
        assert_eq!(t.join().unwrap().map(|f| f.frame), Some(1));
        assert!(p.wait(1, Duration::from_millis(10), &|| false).is_none());
        assert!(p.wait(1, Duration::from_secs(10), &|| true).is_none(), "stopped early");
    }
}
