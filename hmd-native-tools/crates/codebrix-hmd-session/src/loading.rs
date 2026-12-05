//! The session's LOADING STATE: while an application loads (models, textures, fonts, drawings),
//! the library shows a calm loading display (`codebrix_hmd_runtime::activation::loading`: a field
//! of one colour and, unless suppressed, one line) instead of the world, loads at FULL SPEED, and
//! makes everything ready so that the first frame after it does not stall.
//!
//! # The phases ([`LoadingPhase`])
//!
//! ```text
//!   Idle --begin--> FadingIn --(field complete)--> Loading --end, ready--> Warming --> FadingOut --> Idle
//! ```
//!
//! * BEGIN (`cbhmd_loading_begin`, a command: it takes effect in the order of the application's
//!   commands, so everything sent after it is loaded under it). The field fades in over the
//!   world ([`LoadingOptions::fade_in`]); at the start of a session (before its first frame has
//!   run), or with a fade of 0, it is complete at once.
//! * LOADING: the field covers everything; the world is not drawn (the eye passes only clear), so
//!   the GPU and the render thread are free for the uploads. Models are loaded UNPACED (the pacing
//!   protects frames only while the world is visible), and the frame's command budget is
//!   [`LOADING_APPLY_BUDGET`] instead of 1 ms (frames may be late under the field: that does not
//!   show on a uniform colour). Head tracking, the controllers and the display go on; the frame
//!   loop keeps presenting, so the display is never given up. The runtime withholds the activation
//!   flow and the menu meanwhile.
//! * END (`cbhmd_loading_end`, a command too): either NOW (the application says it has loaded
//!   everything), or WHEN READY: the library waits until everything requested before the end is
//!   ready ([`Readiness`]: every model made or failed, every level of detail made, every instance's
//!   waiting commands replayed; textures, environments and grounds are made when their commands
//!   apply, so they are ready by then).
//! * WARMING: what stalls on first use is done under the field. The world is drawn completely in
//!   every warming frame (its fade held off, so a world faded out by the application is drawn too),
//!   which makes the scene's lazily made pipelines (ground, sky, shadows, glows, particles, water,
//!   bloom, the fade and dither variants, the one-pass twins), the first use of every model's
//!   pipelines, bind groups and instance buffers, the uploads still in the queue, the panels'
//!   pictures and the 2D drawings' first redraws (every attached drawing is drawn, shown or not)
//!   happen there. The dynamic render scale, held while only the field was drawn, settles on these
//!   frames. Warming lasts at least [`MIN_WARM_FRAMES`] frames ([`MIN_LIVE_WARM_FRAMES`] on the
//!   headset) and until a frame is QUIET - it makes no new pipeline, redraws no drawing, applies no
//!   command and is recorded in at most 4 ms of CPU time (the session's application judges this,
//!   [`crate::app`]) - and (live) a fifth of a second of frames in a row were on time; at most
//!   [`MAX_WARM_FRAMES`]. Then `LoadingReady` is sent.
//! * FADING OUT: the field fades out over the world ([`LoadingOptions::fade_out`]); at its end the
//!   display is gone and `LoadingEnded` is sent.
//!
//! A begin while warming or fading out goes back to loading (the field comes back up from where it
//! is). Missed refreshes are counted apart while the display is up
//! ([`crate::stats::Statistics::missed_frames_loading`]).

use std::time::Duration;

use codebrix_hmd_runtime::LoadingDisplay;

/// The command budget per frame while loading (a frame may be late under the field; bounded so
/// that frames keep coming at 20 a second or more and the watchdog never fires).
pub const LOADING_APPLY_BUDGET: Duration = Duration::from_millis(50);
/// The fewest warming frames.
pub const MIN_WARM_FRAMES: u32 = 3;
/// The fewest warming frames on a live session (two thirds of a second at 90 Hz; CHOSEN): the
/// dynamic render scale (`codebrix_hmd_runtime::scale`) comes down by at most 2 % a frame, so from
/// its largest 1.4 to its smallest 0.7 in about 35 frames; and the display reports a frame late a
/// frame or two after it. OBSERVED on the headset: with warming ended after 21 frames on time (the
/// scale still coming down) the first frames of the fade-out missed 6 refreshes.
pub const MIN_LIVE_WARM_FRAMES: u32 = 60;
/// The most warming frames (three seconds at 90 Hz): the display goes then whatever is still
/// settling.
pub const MAX_WARM_FRAMES: u32 = 270;
/// On-time frames in a row that end warming on a live session: the dynamic render scale, held
/// while only the field was drawn, settles on the world drawn under the field (OBSERVED on the
/// headset: with the scale held until the field had gone, the forest sample's first second missed
/// 21 refreshes while the scale came down from 1.0 to its floor 0.7; CHOSEN: a fifth of a second
/// of frames on time shows it has come down).
const ON_TIME_FRAMES: u32 = 20;

/// How the loading display looks and fades (the C interface's `CbhmdLoadingOptions`).
#[derive(Debug, Clone, PartialEq)]
pub struct LoadingOptions {
    /// The field's colour, linear RGB.
    pub color: [f32; 3],
    /// The line (`None`: the field alone).
    pub text: Option<String>,
    /// The line's colour (sRGB, straight alpha).
    pub text_color: [u8; 4],
    /// Seconds the field takes to cover the world (0: at once).
    pub fade_in: f32,
    /// Seconds it takes to uncover the world at the end (0: at once).
    pub fade_out: f32,
}

impl Default for LoadingOptions {
    /// The runtime's default display ("LOADING..." in soft white on a dark blue-grey field), fading
    /// in over 0.3 s and out over 0.5 s.
    fn default() -> Self {
        let d = LoadingDisplay::default();
        LoadingOptions { color: d.color, text: d.text, text_color: d.text_color, fade_in: 0.3, fade_out: 0.5 }
    }
}

impl LoadingOptions {
    /// Checks the values (finite, colours 0 to 64, fades 0 to 10 s, a line of at most 200 bytes).
    pub fn validate(&self) -> Result<(), String> {
        if !self.color.iter().all(|c| c.is_finite() && (0.0..=64.0).contains(c)) {
            return Err(format!("the loading colour {:?} must be three finite numbers from 0 to 64 (linear light)", self.color));
        }
        for (name, v) in [("fade_in", self.fade_in), ("fade_out", self.fade_out)] {
            if !(v.is_finite() && (0.0..=10.0).contains(&v)) {
                return Err(format!("{name} {v} must be from 0 to 10 seconds"));
            }
        }
        if self.text.as_ref().is_some_and(|t| t.len() > 200) {
            return Err("the loading line is longer than 200 bytes: keep it short (one or two lines)".to_string());
        }
        Ok(())
    }
}

/// A loading command, applied in the order of the application's commands.
#[derive(Debug, Clone, PartialEq)]
pub enum LoadingCommand {
    /// Show the loading display (again).
    Begin(LoadingOptions),
    /// End it: `when_ready` waits until everything requested so far is ready; otherwise at once
    /// (after warming).
    End {
        /// Wait for readiness.
        when_ready: bool,
    },
}

/// Where the loading state is ([`Loading::phase`]); the numbers cross the C interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u32)]
pub enum LoadingPhase {
    /// No loading display.
    #[default]
    Idle = 0,
    /// The field is covering the world.
    FadingIn = 1,
    /// The field covers everything; the application loads.
    Loading = 2,
    /// Ready: what stalls on first use is being done under the field.
    Warming = 3,
    /// The field is uncovering the world.
    FadingOut = 4,
}

/// What readiness is judged by, read from the scene each frame (see the module documentation).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Readiness {
    /// Models known to the scene.
    pub models: u32,
    /// Of them, made (ready to draw) or failed.
    pub models_done: u32,
    /// Instances with commands waiting for their model.
    pub instances_waiting: u32,
    /// Levels of detail not made yet (a level's model is not ready).
    pub lods_waiting: u32,
}

impl Readiness {
    /// Everything requested is ready.
    pub fn ready(&self) -> bool {
        self.models_done >= self.models && self.instances_waiting == 0 && self.lods_waiting == 0
    }
}

/// The published loading state (`cbhmd_loading_state`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LoadingReport {
    /// The phase.
    pub phase: LoadingPhase,
    /// How much of the view the field covers now, 0 to 1.
    pub cover: f32,
    /// 0 no end asked for, 1 an end when ready, 2 an end now.
    pub end: u32,
    /// Seconds since the loading display was asked for (0 while idle).
    pub seconds: f64,
    /// The readiness as last judged.
    pub readiness: Readiness,
    /// Warming frames so far (of the current or last loading).
    pub warm_frames: u32,
    /// Pipelines made while warming (of the current or last loading).
    pub warm_pipelines: u32,
    /// Late frames while the display was up, over the session (counted as
    /// [`crate::stats::Statistics::missed_frames`] counts them: once per late frame).
    pub missed_while_up: u64,
    /// Loadings completed in this session.
    pub completed: u32,
    /// Seconds the last completed loading took from its begin to the start of its fade-out.
    pub last_seconds: f64,
}

/// What happened this frame, for events.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadingEvent {
    /// Warming finished; the fade-out begins.
    Ready,
    /// The display is gone.
    Ended,
}

/// The loading state machine (see the [module documentation](self)).
#[derive(Debug, Default)]
pub struct Loading {
    options: LoadingOptions,
    phase: LoadingPhase,
    cover: f32,
    end: Option<bool>,
    began_at: f64,
    warm_frames: u32,
    warm_pipelines: u32,
    on_time: u32,
    last_frame_quiet: bool,
    missed_while_up: u64,
    completed: u32,
    last_seconds: f64,
    readiness: Readiness,
    now: f64,
}

impl Loading {
    /// The phase.
    pub fn phase(&self) -> LoadingPhase {
        self.phase
    }

    /// The display is up (any phase but idle).
    pub fn active(&self) -> bool {
        self.phase != LoadingPhase::Idle
    }

    /// Models are loaded unpaced (from the begin until warming is over).
    pub fn unpaced(&self) -> bool {
        matches!(self.phase, LoadingPhase::FadingIn | LoadingPhase::Loading | LoadingPhase::Warming)
    }

    /// The frame's command budget.
    pub fn apply_budget(&self, normal: Duration) -> Duration {
        if self.unpaced() { LOADING_APPLY_BUDGET } else { normal }
    }

    /// The field's colour (linear).
    pub fn color(&self) -> [f32; 3] {
        self.options.color
    }

    /// The world is not drawn this frame (the field covers everything and nothing is warmed).
    pub fn world_hidden(&self) -> bool {
        self.phase == LoadingPhase::Loading
    }

    /// The world is drawn completely this frame, its fade held off (warming).
    pub fn warming(&self) -> bool {
        self.phase == LoadingPhase::Warming
    }

    /// Every attached drawing is drawn, shown or not (loading and warming).
    pub fn draw_every_drawing(&self) -> bool {
        matches!(self.phase, LoadingPhase::Loading | LoadingPhase::Warming)
    }

    /// Applies a command at session time `time`; `shown_any` is whether a frame has been shown yet
    /// (at the start of a session the field is complete at once).
    pub fn apply(&mut self, command: LoadingCommand, time: f64, shown_any: bool) {
        match command {
            LoadingCommand::Begin(options) => {
                let instant = !shown_any || options.fade_in <= 0.0;
                if self.phase == LoadingPhase::Idle {
                    self.began_at = time;
                    self.warm_frames = 0;
                    self.warm_pipelines = 0;
                    self.cover = 0.0;
                }
                self.options = options;
                self.end = None;
                self.phase = if instant || self.cover >= 1.0 {
                    self.cover = 1.0;
                    LoadingPhase::Loading
                } else {
                    LoadingPhase::FadingIn
                };
            }
            LoadingCommand::End { when_ready } => {
                if matches!(self.phase, LoadingPhase::FadingIn | LoadingPhase::Loading) {
                    self.end = Some(when_ready);
                }
            }
        }
    }

    /// One frame's step at session time `time` (`dt` seconds after the last), with the scene's
    /// readiness: returns the display for the runtime (`None`: none) and what happened.
    pub fn update(&mut self, time: f64, dt: f32, readiness: Readiness) -> (Option<LoadingDisplay>, Option<LoadingEvent>) {
        self.now = time;
        self.readiness = readiness;
        let mut event = None;
        match self.phase {
            LoadingPhase::Idle => return (None, None),
            LoadingPhase::FadingIn => {
                self.cover = (self.cover + dt / self.options.fade_in.max(1e-3)).min(1.0);
                if self.cover >= 1.0 {
                    self.phase = LoadingPhase::Loading;
                }
            }
            LoadingPhase::Loading => {
                if let Some(when_ready) = self.end
                    && (!when_ready || readiness.ready())
                {
                    self.phase = LoadingPhase::Warming;
                    self.warm_frames = 0;
                    self.warm_pipelines = 0;
                    self.on_time = 0;
                    self.last_frame_quiet = false;
                }
            }
            LoadingPhase::Warming => {}
            LoadingPhase::FadingOut => {
                self.cover = if self.options.fade_out <= 0.0 { 0.0 } else { (self.cover - dt / self.options.fade_out).max(0.0) };
                if self.cover <= 0.0 {
                    self.phase = LoadingPhase::Idle;
                    self.end = None;
                    event = Some(LoadingEvent::Ended);
                    return (None, event);
                }
            }
        }
        let display = LoadingDisplay { color: self.options.color, cover: self.cover, text: self.options.text.clone(), text_color: self.options.text_color, hold_scale: self.phase == LoadingPhase::Loading };
        (Some(display), event)
    }

    /// After a warming frame was recorded: the pipelines it made, the drawings it redrew and the
    /// commands it applied (all zero: a quiet frame). Returns `Ready` when warming is over (the
    /// fade-out begins from the next frame). `headless`: no refresh timing is waited for.
    pub fn warm_frame(&mut self, pipelines: u32, drawings: u32, commands: u32, headless: bool) -> Option<LoadingEvent> {
        if self.phase != LoadingPhase::Warming {
            return None;
        }
        self.warm_frames += 1;
        self.warm_pipelines += pipelines;
        self.last_frame_quiet = pipelines == 0 && drawings == 0 && commands == 0;
        let settled = self.last_frame_quiet && (headless || self.on_time >= ON_TIME_FRAMES);
        let least = if headless { MIN_WARM_FRAMES } else { MIN_LIVE_WARM_FRAMES };
        if (self.warm_frames >= least && settled) || self.warm_frames >= MAX_WARM_FRAMES {
            self.phase = LoadingPhase::FadingOut;
            self.completed += 1;
            self.last_seconds = self.now - self.began_at;
            if self.options.fade_out <= 0.0 {
                // Gone at once: the next update ends it.
                self.cover = 0.0;
            }
            return Some(LoadingEvent::Ready);
        }
        None
    }

    /// Warming with nothing to warm (a session without a GPU draws nothing): over at once.
    pub fn nothing_to_warm(&mut self) -> Option<LoadingEvent> {
        if self.phase != LoadingPhase::Warming {
            return None;
        }
        self.warm_frames = MIN_WARM_FRAMES - 1;
        self.on_time = ON_TIME_FRAMES;
        self.warm_frame(0, 0, 0, true)
    }

    /// A frame's refresh timing (live): `missed` whether it came a refresh late, and whether the
    /// display was up for it.
    pub fn frame_timing(&mut self, missed: bool, display_up: bool) {
        if display_up && missed {
            self.missed_while_up += 1;
        }
        if self.phase == LoadingPhase::Warming {
            self.on_time = if missed { 0 } else { self.on_time + 1 };
        }
    }

    /// The published state.
    pub fn report(&self) -> LoadingReport {
        LoadingReport {
            phase: self.phase,
            cover: self.cover,
            end: match self.end {
                None => 0,
                Some(true) => 1,
                Some(false) => 2,
            },
            seconds: if self.phase == LoadingPhase::Idle { 0.0 } else { self.now - self.began_at },
            readiness: self.readiness,
            warm_frames: self.warm_frames,
            warm_pipelines: self.warm_pipelines,
            missed_while_up: self.missed_while_up,
            completed: self.completed,
            last_seconds: self.last_seconds,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready() -> Readiness {
        Readiness { models: 3, models_done: 3, ..Readiness::default() }
    }

    fn pending() -> Readiness {
        Readiness { models: 3, models_done: 1, ..Readiness::default() }
    }

    /// Begin at the start of a session: complete at once; end when ready waits for the models;
    /// warming needs quiet frames; the fade-out runs its time; the events come once each.
    #[test]
    fn the_phases_run_in_order_and_wait_for_readiness() {
        let mut l = Loading::default();
        assert!(!l.active() && l.update(0.0, 0.011, ready()).0.is_none());
        l.apply(LoadingCommand::Begin(LoadingOptions::default()), 0.0, false);
        assert_eq!(l.phase(), LoadingPhase::Loading, "no frame shown yet: covered at once");
        let (d, _) = l.update(0.011, 0.011, pending());
        assert_eq!(d.unwrap().cover, 1.0);
        assert!(l.world_hidden() && l.unpaced() && l.draw_every_drawing());
        assert_eq!(l.apply_budget(Duration::from_millis(1)), LOADING_APPLY_BUDGET);
        // An end when ready waits while models are pending.
        l.apply(LoadingCommand::End { when_ready: true }, 0.02, true);
        for k in 0..10 {
            l.update(0.03 + k as f64 * 0.011, 0.011, pending());
            assert_eq!(l.phase(), LoadingPhase::Loading);
        }
        l.update(0.2, 0.011, ready());
        assert!(l.warming() && !l.world_hidden());
        // Warming: at least three frames, and only quiet ones end it.
        assert_eq!(l.warm_frame(4, 0, 0, true), None);
        assert_eq!(l.warm_frame(0, 1, 0, true), None);
        assert_eq!(l.warm_frame(0, 0, 0, true), Some(LoadingEvent::Ready), "third frame, quiet");
        assert_eq!(l.phase(), LoadingPhase::FadingOut);
        assert_eq!(l.report().warm_pipelines, 4);
        // The fade-out: 0.5 s.
        let mut t = 0.21;
        let mut ended = 0;
        let mut covers = Vec::new();
        for _ in 0..60 {
            t += 0.011;
            let (d, e) = l.update(t, 0.011, ready());
            if let Some(d) = d {
                covers.push(d.cover);
            }
            if e == Some(LoadingEvent::Ended) {
                ended += 1;
            }
        }
        assert_eq!(ended, 1);
        assert!(covers.windows(2).all(|w| w[1] <= w[0]), "monotone");
        assert!((44..=46).contains(&covers.len()), "0.5 s at 90 Hz: {}", covers.len());
        assert_eq!(l.phase(), LoadingPhase::Idle);
        assert_eq!(l.report().completed, 1);
        assert!(!l.unpaced());
    }

    /// Live, warming also waits for frames on time; an end now skips the readiness; a begin
    /// during the fade-out brings the field back from where it was.
    #[test]
    fn live_warming_waits_for_frames_on_time_and_a_new_begin_takes_over() {
        let mut l = Loading::default();
        l.apply(LoadingCommand::Begin(LoadingOptions { fade_in: 0.2, ..LoadingOptions::default() }), 5.0, true);
        assert_eq!(l.phase(), LoadingPhase::FadingIn);
        let (d, _) = l.update(5.011, 0.011, pending());
        assert!(d.unwrap().cover > 0.0 && l.phase() == LoadingPhase::FadingIn);
        // An end now during the fade-in: honoured once the field is complete.
        l.apply(LoadingCommand::End { when_ready: false }, 5.02, true);
        for k in 0..30 {
            l.update(5.02 + k as f64 * 0.011, 0.011, pending());
        }
        assert!(l.warming(), "{:?}", l.phase());
        for _ in 0..5 {
            l.frame_timing(true, true);
            assert_eq!(l.warm_frame(0, 0, 0, false), None, "late frames keep it warming");
        }
        // On time from now: done once both the fewest live frames and the on-time run are reached.
        let mut frames = 5;
        loop {
            l.frame_timing(false, true);
            frames += 1;
            if l.warm_frame(0, 0, 0, false).is_some() {
                break;
            }
        }
        assert_eq!(frames, MIN_LIVE_WARM_FRAMES.max(5 + ON_TIME_FRAMES));
        assert_eq!(l.report().missed_while_up, 5);
        // A new begin during the fade-out.
        l.update(6.0, 0.011, ready());
        let cover = l.report().cover;
        assert!(cover < 1.0 && cover > 0.0);
        l.apply(LoadingCommand::Begin(LoadingOptions::default()), 6.0, true);
        assert_eq!(l.phase(), LoadingPhase::FadingIn);
        assert!((l.report().cover - cover).abs() < 1e-6, "from where it was");
        // Warming never runs past its limit.
        let mut l = Loading::default();
        l.apply(LoadingCommand::Begin(LoadingOptions::default()), 0.0, false);
        l.apply(LoadingCommand::End { when_ready: false }, 0.0, false);
        l.update(0.01, 0.01, pending());
        let mut frames = 0;
        while l.warm_frame(1, 0, 0, false).is_none() {
            frames += 1;
        }
        assert_eq!(frames + 1, MAX_WARM_FRAMES);
    }

    #[test]
    fn options_are_checked() {
        assert!(LoadingOptions::default().validate().is_ok());
        assert!(LoadingOptions { fade_in: -1.0, ..LoadingOptions::default() }.validate().is_err());
        assert!(LoadingOptions { color: [f32::NAN, 0.0, 0.0], ..LoadingOptions::default() }.validate().is_err());
        assert!(LoadingOptions { text: Some("x".repeat(201)), ..LoadingOptions::default() }.validate().is_err());
    }
}
