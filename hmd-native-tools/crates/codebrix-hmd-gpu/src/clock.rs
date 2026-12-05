//! [`DrawingClock`]: a clock that turns the session's scene time into the time a DRAWING runs on
//! (a 2D animation on a panel, an animated texture, a scripted sequence) - pause, resume, speed,
//! seek and named points in time ([`TimePoints`]) - and [`ScaledTime`], one part's own time scale
//! on top of a clock.
//!
//! THE CLOCK IT FOLLOWS is whatever time the caller ticks it with; it is designed for a session's
//! scene time (seconds, advancing once per frame), the one time everything that moves by itself
//! follows. A drawing clock is a view of that time with its own pause, speed and seek: it is
//! TICKED once per frame ([`DrawingClock::tick`]) and answers the frame's [`ClockTick`] (the
//! drawing's time, the step since the previous frame, the frame number and the named points). It
//! reads no clock of its own, so a test drives it with any times it likes.
//!
//! WHERE IT IS USED: the session's 2D drawings are timed by codebrix-hmd-animation's own playback
//! controller (advanced by the scene time's step each frame), not by this clock; that crate reads
//! the [`TimePoints`] type (a timeline marker placed at a named point), and its tests tick a
//! [`DrawingClock`]. The clock and [`ScaledTime`] are kept as this crate's public API.
//!
//! What this clock does NOT do, compared with the browser canvas clock it is made from: it does
//! not follow or control a shared page timeline (there is none), it starts no sounds at named
//! points (sound is the application's, on the managed side; it reads the points and plays its own
//! sounds), and it reads no browser timestamps.
//!
//! The clock is a cheap shared handle (`Send` and `Sync`): one thread may pause or seek it while
//! another ticks it; a change takes effect at the next tick.

use std::sync::{Arc, Mutex, MutexGuard};

use crate::time_points::TimePoints;

/// One frame's time as a drawing sees it ([`DrawingClock::tick`]).
#[derive(Clone, Debug, PartialEq)]
pub struct ClockTick {
    /// The frame number of the clock: 1 for its first tick, counting every tick (paused ones
    /// too).
    pub number: u64,
    /// The drawing's time, seconds on the clock's timeline.
    pub time: f64,
    /// Seconds of clock time since the previous tick: 0 while paused, 0 on the first tick and on
    /// the tick after a resume or a seek; real seconds times the speed otherwise.
    pub delta: f64,
    /// The clock's time at the previous tick (None for the first): with [`TimePoints::crossed`],
    /// whether this tick reached a named point.
    pub previous_time: Option<f64>,
    /// The clock's named points, as they were at this tick.
    pub points: TimePoints,
}

/// A drawing's clock: a view of the time it is ticked with (meant to be the session's scene time)
/// with its own pause, speed, seek and named points, ticked once per frame
/// ([`DrawingClock::tick`]). A cheap
/// shared handle (`Send` and `Sync`): clones are the same clock, and a change made on one
/// thread takes effect at the next tick.
#[derive(Clone, Debug, Default)]
pub struct DrawingClock {
    inner: Arc<Mutex<ClockState>>,
}

impl PartialEq for DrawingClock {
    /// Two handles are equal when they are the same clock.
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }
}

impl DrawingClock {
    /// A running clock at normal speed, at time 0.
    pub fn new() -> DrawingClock {
        DrawingClock::default()
    }

    fn state(&self) -> MutexGuard<'_, ClockState> {
        // A poisoned clock (a panic while it was locked) still holds valid numbers.
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Stops the clock: from the next tick on its time stands still and its delta is 0 (ticks
    /// are still counted).
    pub fn pause(&self) {
        self.state().paused = true;
    }

    /// Starts the clock again from the time at which it was paused (the paused span is not
    /// counted: the first tick after a resume adds no time).
    pub fn resume(&self) {
        let mut state = self.state();
        if state.paused {
            state.paused = false;
            state.skip_next = true;
        }
    }

    /// Pauses a running clock or resumes a paused one; true when it is now paused.
    pub fn toggle(&self) -> bool {
        if self.is_paused() {
            self.resume();
            false
        } else {
            self.pause();
            true
        }
    }

    /// True while the clock is paused.
    pub fn is_paused(&self) -> bool {
        self.state().paused
    }

    /// Sets how fast the clock runs: 1 is real time, 0.5 half speed, 2 double. A negative or
    /// non-finite speed is taken as 0 (the time stands still, as when paused).
    pub fn set_speed(&self, speed: f64) {
        self.state().speed = if speed.is_finite() && speed > 0.0 { speed } else { 0.0 };
    }

    /// How fast the clock runs (1 is real time).
    pub fn speed(&self) -> f64 {
        self.state().speed
    }

    /// The clock's time, seconds, at the last tick (or as sought since).
    pub fn elapsed(&self) -> f64 {
        self.state().elapsed
    }

    /// The number of the last tick (0 before the first).
    pub fn frames(&self) -> u64 {
        self.state().frames
    }

    /// Moves the clock to `seconds` on its timeline (0 to start again; a non-finite value is
    /// taken as 0); the next tick shows exactly that time. Named points between the old and the
    /// new time count as crossed at that tick when the clock moved forward, not when it moved back
    /// ([`TimePoints::crossed`] with the tick's `previous_time`).
    pub fn seek(&self, seconds: f64) {
        let mut state = self.state();
        state.elapsed = if seconds.is_finite() { seconds } else { 0.0 };
        state.skip_next = true;
    }

    /// Defines a named point in time on the clock's timeline, or moves an existing one.
    pub fn define_point(&self, name: &str, seconds: f64) {
        self.state().points.define(name, seconds);
    }

    /// Removes a named point; false when there was none of that name.
    pub fn remove_point(&self, name: &str) -> bool {
        self.state().points.remove(name)
    }

    /// The clock's named points now.
    pub fn points(&self) -> TimePoints {
        self.state().points.clone()
    }

    /// The frame's time at scene time `scene_time` (seconds; any origin, normally the session's).
    /// Call once per frame. The same scene time again (two parts of one frame ticking the same
    /// clock) gives the same tick; a scene time that goes back adds no time.
    pub fn tick(&self, scene_time: f64) -> ClockTick {
        self.state().tick(scene_time)
    }
}

/// The clock's arithmetic.
#[derive(Clone, Debug)]
struct ClockState {
    last_scene_time: Option<f64>,
    last_tick: Option<ClockTick>,
    elapsed: f64,
    frames: u64,
    paused: bool,
    /// The next tick after a resume or a seek adds no time.
    skip_next: bool,
    speed: f64,
    points: TimePoints,
}

impl Default for ClockState {
    fn default() -> Self {
        ClockState { last_scene_time: None, last_tick: None, elapsed: 0.0, frames: 0, paused: false, skip_next: false, speed: 1.0, points: TimePoints::default() }
    }
}

impl ClockState {
    fn tick(&mut self, scene_time: f64) -> ClockTick {
        if let (Some(last), Some(tick)) = (self.last_scene_time, &self.last_tick)
            && last == scene_time
        {
            return tick.clone();
        }
        let real = match self.last_scene_time {
            Some(last) if scene_time.is_finite() => (scene_time - last).max(0.0),
            _ => 0.0,
        };
        if scene_time.is_finite() {
            self.last_scene_time = Some(scene_time);
        }
        let previous_time = self.last_tick.as_ref().map(|t| t.time);
        let delta = if self.paused || self.skip_next { 0.0 } else { real * self.speed };
        if !self.paused {
            self.skip_next = false;
        }
        self.elapsed += delta;
        self.frames += 1;
        let tick = ClockTick { number: self.frames, time: self.elapsed, delta, previous_time, points: self.points.clone() };
        self.last_tick = Some(tick.clone());
        tick
    }
}

/// One part's own timeline on top of a clock: the clock's time through a straight line whose
/// slope is the part's time scale (with the default scale of 1 it IS the clock's time, value for
/// value). A scale that changes continues from the part's time at its last tick, so the part's
/// time never jumps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScaledTime {
    scale: f64,
    clock_at: f64,
    part_at: f64,
    last_clock: Option<f64>,
}

impl Default for ScaledTime {
    fn default() -> Self {
        ScaledTime { scale: 1.0, clock_at: 0.0, part_at: 0.0, last_clock: None }
    }
}

impl ScaledTime {
    /// The part's time at the clock's time `clock`.
    fn at(&self, clock: f64) -> f64 {
        self.part_at + (clock - self.clock_at) * self.scale
    }

    /// The tick as the part sees it at `scale`: its time, delta and previous time on the part's
    /// line (number and points are the clock's). A part that has not ticked yet takes the scale
    /// from the clock's time 0, so its time is the scale times the clock's.
    pub fn tick(&mut self, scale: f64, tick: &ClockTick) -> ClockTick {
        if scale != self.scale {
            if let Some(last) = self.last_clock {
                self.part_at = self.at(last);
                self.clock_at = last;
            }
            self.scale = scale;
        }
        self.last_clock = Some(tick.time);
        ClockTick { time: self.at(tick.time), delta: tick.delta * self.scale, previous_time: tick.previous_time.map(|p| self.at(p)), ..tick.clone() }
    }
}

#[cfg(test)]
mod tests {
    use super::{ClockTick, DrawingClock, ScaledTime};

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn the_first_tick_is_time_zero_and_later_ticks_add_the_scene_time() {
        let clock = DrawingClock::new();
        let first = clock.tick(100.0);
        assert_eq!((first.number, first.time, first.delta, first.previous_time), (1, 0.0, 0.0, None));
        let second = clock.tick(100.5);
        assert!(close(second.time, 0.5) && close(second.delta, 0.5));
        assert_eq!(second.previous_time, Some(0.0));
        assert_eq!(clock.frames(), 2);
    }

    #[test]
    fn the_same_scene_time_gives_the_same_tick_and_going_back_adds_nothing() {
        let clock = DrawingClock::new();
        clock.tick(1.0);
        let a = clock.tick(2.0);
        assert_eq!(clock.tick(2.0), a);
        let back = clock.tick(1.5);
        assert!(close(back.time, 1.0) && back.delta == 0.0);
    }

    #[test]
    fn a_paused_clock_stands_still_and_a_resume_does_not_count_the_pause() {
        let clock = DrawingClock::new();
        clock.tick(0.0);
        clock.tick(1.0);
        clock.pause();
        assert!(clock.is_paused());
        let paused = clock.tick(2.0);
        assert!(close(paused.time, 1.0) && paused.delta == 0.0);
        clock.tick(5.0);
        assert!(!clock.toggle());
        let resumed = clock.tick(6.0);
        assert!(close(resumed.time, 1.0) && resumed.delta == 0.0, "the first tick after a resume adds nothing");
        assert!(close(clock.tick(6.25).time, 1.25));
    }

    #[test]
    fn speed_scales_and_a_bad_speed_stops() {
        let clock = DrawingClock::new();
        clock.tick(0.0);
        clock.set_speed(2.0);
        assert!(close(clock.tick(1.0).time, 2.0));
        clock.set_speed(-3.0);
        assert_eq!(clock.speed(), 0.0);
        assert!(close(clock.tick(2.0).time, 2.0));
        clock.set_speed(f64::NAN);
        assert_eq!(clock.speed(), 0.0);
    }

    #[test]
    fn a_seek_shows_exactly_the_sought_time_and_crosses_points_only_forwards() {
        let clock = DrawingClock::new();
        clock.define_point("title in", 4.0);
        clock.tick(0.0);
        clock.tick(1.0);
        clock.seek(10.0);
        let t = clock.tick(1.7);
        assert_eq!(t.time, 10.0);
        assert!(t.points.crossed("title in", t.previous_time, t.time));
        clock.seek(2.0);
        let back = clock.tick(1.8);
        assert_eq!(back.time, 2.0);
        assert!(!back.points.crossed("title in", back.previous_time, back.time));
        let on = clock.tick(3.8);
        assert!(on.points.crossed("title in", on.previous_time, on.time));
    }

    #[test]
    fn points_are_defined_moved_and_removed_on_the_clock() {
        let clock = DrawingClock::new();
        clock.define_point("a", 1.0);
        clock.define_point("a", 2.0);
        assert_eq!(clock.points().time("a"), Some(2.0));
        assert!(clock.remove_point("a"));
        assert!(!clock.remove_point("a"));
    }

    #[test]
    fn clones_are_the_same_clock_and_it_crosses_threads() {
        let clock = DrawingClock::new();
        let other = clock.clone();
        assert_eq!(clock, other);
        assert_ne!(clock, DrawingClock::new());
        std::thread::spawn(move || other.pause()).join().unwrap();
        assert!(clock.is_paused());
    }

    fn tick(time: f64, delta: f64, previous: Option<f64>) -> ClockTick {
        ClockTick { number: 1, time, delta, previous_time: previous, points: Default::default() }
    }

    #[test]
    fn a_scaled_time_is_the_clock_times_the_scale_and_never_jumps() {
        let mut part = ScaledTime::default();
        assert_eq!(part.tick(1.0, &tick(3.0, 0.1, Some(2.9))).time, 3.0);
        let mut half = ScaledTime::default();
        let t = half.tick(0.5, &tick(4.0, 0.2, Some(3.8)));
        assert!(close(t.time, 2.0) && close(t.delta, 0.1) && close(t.previous_time.unwrap(), 1.9));
        // The scale changes at clock 6 (part time 3): the line continues from there.
        half.tick(0.5, &tick(6.0, 0.2, Some(5.8)));
        let after = half.tick(2.0, &tick(7.0, 1.0, Some(6.0)));
        assert!(close(after.time, 3.0 + 2.0), "{}", after.time);
    }
}
