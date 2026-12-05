//! The event queue: what happened, for the application to drain ([`EventQueue::poll`]).
//!
//! The render thread (or a headless step) appends; callers drain from any thread. The
//! queue is bounded ([`EVENT_CAPACITY`]); when it is full the oldest `Log` event is dropped
//! first (else the oldest event), and the next `Log` line says how many were dropped. An
//! event's text is UTF-8 of at most [`EVENT_TEXT_BYTES`] bytes; a longer text is cut at a
//! character boundary and ends in "...".

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

/// The most events held.
pub const EVENT_CAPACITY: usize = 4096;
/// The most bytes of an event's text (the C interface's buffer is one byte larger, so it
/// can hold a terminating NUL for C callers that want one).
pub const EVENT_TEXT_BYTES: usize = 255;

/// Event kinds: the numbers cross the C interface (`CbhmdEvent.kind`) and are copied into
/// the managed `VrEventKind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum EventKind {
    /// The head was recentred (both Windows buttons, RECENTRE, put on, the start, or the
    /// application's request); the world stays where it was, the eye height above the play
    /// space's floor is re-calibrated, the altitude is kept.
    Recentred = 1,
    /// A controller's heading was aligned by a menu tap (hand): the menu button alignment rule
    /// (`codebrix_hmd_tracking::controllers`), a short tap of a parked controller's MENU button,
    /// judged by the cameras when they track the controllers' LEDs.
    Aligned = 2,
    /// A menu tap could not align a controller (hand, text: why).
    AlignFailed = 3,
    /// A menu tap was refused by the cameras (hand, text: the short hint).
    TapRefused = 4,
    /// HOLD TO STRAIGHTEN set a heading (hand, f0: radians turned).
    Straightened = 5,
    /// STRAIGHTEN ON RETURN set a heading (hand, f0: radians turned).
    StraightenedOnReturn = 6,
    /// The wear sensor: put on.
    PutOn = 7,
    /// The wear sensor: taken off.
    TakenOff = 8,
    /// A headset volume-up press.
    VolumeUp = 9,
    /// A headset volume-down press.
    VolumeDown = 10,
    /// A line about the controllers worth showing (text).
    ControllerNotice = 11,
    /// A controller appeared (hand).
    ControllerConnected = 12,
    /// A controller went away (hand).
    ControllerLost = 13,
    /// The cameras lost the head's position (rotation only meanwhile).
    HeadPositionLost = 14,
    /// The cameras track the head's position again.
    HeadPositionRegained = 15,
    /// The menu opened.
    MenuOpened = 16,
    /// The menu's highlight moved (i0: the entry's id).
    MenuMoved = 17,
    /// The menu closed.
    MenuClosed = 18,
    /// A menu entry was chosen (i0: its id; the built-ins are negative).
    MenuChosen = 19,
    /// REALIGN began.
    RealignStarted = 20,
    /// REALIGN is done.
    RealignFinished = 21,
    /// A clip played once finished on a model instance (handle: the instance, i0: the
    /// animation state, i1: the clip).
    ClipFinished = 22,
    /// A resource became ready (handle).
    ResourceReady = 23,
    /// A resource failed (handle, text: why).
    ResourceFailed = 24,
    /// A 2D drawing's time entered or left a cue of its timeline, or its playback that does not
    /// loop ended (handle: the drawing; i0: `drawings::CUE_ENTERED`, `CUE_LEFT` or
    /// `PLAYBACK_ENDED`; text: the cue).
    DrawingCue = 25,
    /// The GPU reported an error (text).
    GraphicsError = 26,
    /// A line for the application's log (i0: level 0 error .. 4 trace; text).
    Log = 27,
    /// The native side is ending the session (text: why).
    Stopping = 28,
    /// The loading display's work is done: everything asked for is ready and warmed, the display
    /// begins to fade out (i0: the models made or failed; f0: seconds since it was asked for).
    LoadingReady = 29,
    /// The loading display is gone: the world is shown again (f0: seconds since it was asked for).
    LoadingEnded = 30,
}

/// Log levels (`Log` events' i0, and the threshold of [`set_log_level`]).
pub mod level {
    /// Errors.
    pub const ERROR: i32 = 0;
    /// Warnings.
    pub const WARNING: i32 = 1;
    /// Information: the runtime's start-up, status and summary lines.
    pub const INFO: i32 = 2;
    /// Details.
    pub const DEBUG: i32 = 3;
    /// Everything.
    pub const TRACE: i32 = 4;
}

/// The process-wide log threshold: `Log` events above it are not queued.
static LOG_LEVEL: AtomicU32 = AtomicU32::new(level::INFO as u32);

/// Sets which `Log` events are queued: those of `level` or below (0 error .. 4 trace).
pub fn set_log_level(level: u32) {
    LOG_LEVEL.store(level.min(4), Ordering::Relaxed);
}

/// The log threshold now.
pub fn log_level() -> u32 {
    LOG_LEVEL.load(Ordering::Relaxed)
}

/// One event.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    /// What happened.
    pub kind: EventKind,
    /// The hand (0 left, 1 right), or -1.
    pub hand: i32,
    /// A resource or instance, or 0.
    pub handle: u64,
    /// The frame it belongs to.
    pub frame: u64,
    /// Seconds since the session opened.
    pub time: f64,
    /// Whole-number payloads.
    pub i0: i32,
    /// Second whole-number payload.
    pub i1: i32,
    /// Number payloads.
    pub f0: f32,
    /// Second number payload.
    pub f1: f32,
    /// Text (at most [`EVENT_TEXT_BYTES`] bytes of UTF-8).
    pub text: String,
}

impl Event {
    /// An event of `kind` with no payload.
    pub fn new(kind: EventKind, frame: u64, time: f64) -> Self {
        Self { kind, hand: -1, handle: 0, frame, time, i0: 0, i1: 0, f0: 0.0, f1: 0.0, text: String::new() }
    }

    /// With a hand.
    pub fn hand(mut self, hand: usize) -> Self {
        self.hand = hand as i32;
        self
    }

    /// With a text (cut to [`EVENT_TEXT_BYTES`]).
    pub fn text(mut self, text: &str) -> Self {
        self.text = truncate(text);
        self
    }
}

/// `text` cut to at most [`EVENT_TEXT_BYTES`] bytes at a character boundary, ending in
/// "..." when cut.
pub fn truncate(text: &str) -> String {
    if text.len() <= EVENT_TEXT_BYTES {
        return text.to_string();
    }
    let mut end = EVENT_TEXT_BYTES - 3;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &text[..end])
}

#[derive(Debug, Default)]
struct Inner {
    queue: VecDeque<Event>,
    dropped: u32,
}

/// The bounded event queue (see the [module documentation](self)).
#[derive(Debug, Default)]
pub struct EventQueue {
    inner: Mutex<Inner>,
}

impl EventQueue {
    /// Appends `event` (a `Log` above the log level is not queued).
    pub fn push(&self, event: Event) {
        if event.kind == EventKind::Log && event.i0 > log_level() as i32 {
            return;
        }
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if inner.dropped > 0 && inner.queue.len() < EVENT_CAPACITY - 1 {
            let n = std::mem::take(&mut inner.dropped);
            let note = Event { i0: level::WARNING, ..Event::new(EventKind::Log, event.frame, event.time) }.text(&format!("{n} event(s) dropped: the event queue was full"));
            inner.queue.push_back(note);
        }
        if inner.queue.len() >= EVENT_CAPACITY {
            let victim = inner.queue.iter().position(|e| e.kind == EventKind::Log).unwrap_or(0);
            inner.queue.remove(victim);
            inner.dropped += 1;
        }
        inner.queue.push_back(event);
    }

    /// Takes up to `max` events, oldest first.
    pub fn poll(&self, max: usize) -> Vec<Event> {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let n = max.min(inner.queue.len());
        inner.queue.drain(..n).collect()
    }

    /// Events waiting.
    pub fn len(&self) -> usize {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).queue.len()
    }

    /// Whether none are waiting.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_queue_drops_log_lines_first_and_says_so() {
        let q = EventQueue::default();
        q.push(Event::new(EventKind::Log, 0, 0.0).text("old line"));
        for k in 0..EVENT_CAPACITY {
            q.push(Event { i0: k as i32, ..Event::new(EventKind::MenuMoved, 1, 0.0) });
        }
        assert_eq!(q.len(), EVENT_CAPACITY);
        let first = q.poll(1);
        assert_eq!(first[0].kind, EventKind::MenuMoved, "the log line went first");
        assert_eq!(first[0].i0, 0);
        let rest = q.poll(10);
        assert_eq!(rest.len(), 10);
        q.push(Event::new(EventKind::PutOn, 2, 0.0));
        let all = q.poll(usize::MAX);
        let note = all.iter().find(|e| e.kind == EventKind::Log).expect("a note");
        assert!(note.text.contains("1 event(s) dropped"), "{}", note.text);
        assert_eq!(all.last().unwrap().kind, EventKind::PutOn);
    }

    #[test]
    fn long_texts_are_cut_at_a_character_boundary() {
        let t = truncate(&"é".repeat(200));
        assert!(t.len() <= EVENT_TEXT_BYTES && t.ends_with("...") && t.is_char_boundary(t.len() - 3));
        assert_eq!(truncate("short"), "short");
    }
}
