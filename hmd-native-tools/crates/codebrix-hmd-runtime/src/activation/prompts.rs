//! The large central plate's scheduler: which of the messages that are due is shown, and
//! when it may change, so that every message stays up long enough to be read. Part of the
//! activation flow, so every application gets it.
//!
//! WHY A SCHEDULER (OBSERVED with the Odyssey's controllers): while a controller is switched
//! off its hidraw node stays listed for about 15 s, and every start attempt the controller
//! manager makes meanwhile (each failing after 0.25 s; at least a second apart, see
//! `codebrix_hmd_tracking::controllers::ControllerManagerConfig::retry_after_failure`; the
//! recorded session the test below replays had them every 2 s) turns its state from absent
//! to "reading its calibration" and back. A prompt that simply followed the state flashed
//! between "RIGHT CONTROLLER CONNECTION LOST ..." and "RIGHT CONTROLLER RECONNECTING..."
//! (the second for a quarter of a second at every attempt), too quickly to read, and with
//! both controllers out only one of them was ever shown.
//!
//! The rules here:
//! * Each kind of message has a slot ([`Slot`]): the outage of the controllers (one
//!   block that names every controller that is out), and the activation of parked
//!   controllers. The text of a slot does not depend on the state that flickers (absent or
//!   reconnecting is the same outage).
//! * All slots due are shown together, one block each, on one plate (no rotation).
//! * A slot's text changes, and a slot disappears, only after the new state has held for
//!   [`SETTLE_S`] and the text shown has been up for its reading time ([`dwell_s`]: 0.3 s
//!   a word plus 1.5 s, at least 3 s). The activation slot disappears at once when the
//!   last parked controller is activated (its message is then done, not flickering).
//! * A critical hint (a refused tap) pre-empts the plate while it lasts (the activation
//!   flow shows it instead, [`super::Interface`]); the scheduler goes on meanwhile.

/// A new state must hold this long before the shown text follows it, seconds (chosen,
/// 0.4: longer than one failing start attempt, 0.25 s).
pub const SETTLE_S: f64 = 0.4;

/// The plate changes at most once in this long, seconds (chosen, 1.5: two slots changing
/// one after the other are not seen as a flicker), except when a message is added to an
/// empty plate or the activation message is done.
pub const PLATE_GAP_S: f64 = 1.5;

/// How long a text must stay up before it may change or go: 0.3 s a word plus 1.5 s, at
/// least 3 s (a rule of thumb for reading time).
pub fn dwell_s(text: &str) -> f64 {
    (0.3 * text.split_whitespace().count() as f64 + 1.5).max(3.0)
}

/// The kinds of message, in the order they are stacked on the plate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    /// Controllers whose link is lost (absent, silent or reconnecting).
    Outage,
    /// Parked controllers waiting for their menu tap.
    Activation,
}

impl Slot {
    /// All slots, top to bottom.
    pub const ALL: [Slot; 2] = [Slot::Outage, Slot::Activation];

    /// Whether the slot disappears at once when no longer due (its message is done).
    fn leaves_at_once(self) -> bool {
        self == Slot::Activation
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
struct SlotState {
    /// The text shown and since when.
    shown: Option<(String, f64)>,
    /// The text wanted (or `None`: nothing) and since when it has been wanted.
    wanted: Option<(Option<String>, f64)>,
}

/// See the module documentation.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PromptScheduler {
    slots: [SlotState; 2],
    /// When the plate last changed.
    changed_at: Option<f64>,
}

impl PromptScheduler {
    /// One frame at `now` (seconds): what each slot would say now (`None`: nothing).
    /// Returns the plate's text (the blocks shown, top to bottom, a blank line between),
    /// or `None` when nothing is shown.
    pub fn update(&mut self, now: f64, due: [Option<String>; 2]) -> Option<String> {
        let empty = self.slots.iter().all(|s| s.shown.is_none());
        let gap_passed = self.changed_at.is_none_or(|t| now - t >= PLATE_GAP_S);
        let mut changed = false;
        for (k, (state, want)) in self.slots.iter_mut().zip(due).enumerate() {
            let slot = Slot::ALL[k];
            if state.shown.as_ref().map(|s| &s.0) == want.as_ref() {
                state.wanted = None;
                continue;
            }
            let since = match &state.wanted {
                Some((w, since)) if *w == want => *since,
                _ => {
                    state.wanted = Some((want.clone(), now));
                    now
                }
            };
            let settled = now - since >= SETTLE_S;
            let read = state.shown.as_ref().is_none_or(|(text, at)| now - at >= dwell_s(text));
            let may = gap_passed || empty;
            match want {
                None if slot.leaves_at_once() => {
                    state.shown = None;
                    state.wanted = None;
                    changed = true;
                }
                None if settled && read && may => {
                    state.shown = None;
                    state.wanted = None;
                    changed = true;
                }
                // A first message on an empty plate appears at once; anything else waits
                // for the reading time of what is shown and the plate's gap.
                Some(text) if (state.shown.is_none() && empty) || (settled && read && may) => {
                    state.shown = Some((text, now));
                    state.wanted = None;
                    changed = true;
                }
                _ => {}
            }
        }
        if changed {
            self.changed_at = Some(now);
        }
        let blocks: Vec<&str> = self.slots.iter().filter_map(|s| s.shown.as_ref().map(|(t, _)| t.as_str())).collect();
        (!blocks.is_empty()).then(|| blocks.join("\n\n"))
    }
}

/// The outage block for the controllers out (left, right), or `None`.
pub fn outage_text(out: [bool; 2]) -> Option<String> {
    let who = match out {
        [true, true] => "BOTH CONTROLLERS",
        [true, false] => "LEFT CONTROLLER",
        [false, true] => "RIGHT CONTROLLER",
        [false, false] => return None,
    };
    Some(format!("{who}: CONNECTION LOST\nRECONNECTING BY ITSELF\n(IF NOT: PRESS ITS\nWINDOWS BUTTON ONCE)"))
}

/// The activation block while a controller is parked. (One text: the ready cue is the
/// parked picture's arrow turning green. A second text, "TAP MENU NOW", flipped with the
/// readiness, which toggles whenever the controller is held at the edge of the
/// tolerance: one more message changing faster than it can be read.)
pub fn activation_text(parked: bool) -> Option<String> {
    parked.then(|| "HOLD EACH CONTROLLER\nWHERE IT IS SHOWN,\nTHEN TAP MENU".to_string())
}

/// What the plate says while a controller is parked: with the cameras judging taps
/// (`judged`), to line it up with its picture - or, for a controller the cameras have not seen
/// for a moment (`unseen`, no ghost to line up), to hold it up in front until its ghost shows;
/// without cameras (a tap is accepted as it comes), to point it straight ahead and tap.
pub fn activation_text_for(parked: bool, judged: bool, unseen: [bool; 2]) -> Option<String> {
    if !parked {
        return None;
    }
    if !judged {
        return Some("POINT EACH CONTROLLER\nSTRAIGHT AHEAD,\nTHEN TAP MENU".to_string());
    }
    let who = match unseen {
        [true, true] => "BOTH CONTROLLERS",
        [true, false] => "THE LEFT CONTROLLER",
        [false, true] => "THE RIGHT CONTROLLER",
        [false, false] => return activation_text(true),
    };
    Some(format!("HOLD {who} UP\nIN FRONT OF YOU\nUNTIL ITS GHOST SHOWS"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The events of a recorded play session between 260 and 350 s: the right switched off
    /// (silent from 261 s, gone at 266.1 s, start attempts failing every 2 s from 267.7 s,
    /// each "reading its calibration" for 0.25 s), the left gone at 279.6 s, the right back
    /// (reading 281.7 s, parked 285.4 s, tapped 293.4 s), the left back (reading 336.8 s,
    /// parked 340.4 s, tapped 343.3 s). The plate never changes faster than the reading
    /// time of what it showed, both outages are named together, and the activation shows
    /// beside the left's outage while the right is parked.
    #[test]
    fn play_5_connection_messages_are_readable() {
        // (out left, out right, parked any, ready) at time t.
        let state = |t: f64| {
            // (Absent, silent or reading its calibration: out. The right's flickering
            // start attempts, reading its calibration for 0.25 s every 2 s, do not change
            // that.)
            let right_out = (261.0..285.4).contains(&t);
            let left_out = (279.6..340.4).contains(&t);
            let parked = (285.4..293.4).contains(&t) || (340.4..343.3).contains(&t);
            ([left_out, right_out], parked)
        };
        let mut s = PromptScheduler::default();
        let mut shown: Vec<(f64, Option<String>)> = Vec::new();
        let mut t = 255.0;
        while t < 350.0 {
            let (out, parked) = state(t);
            let text = s.update(t, [outage_text(out), activation_text(parked)]);
            if shown.last().is_none_or(|(_, last)| *last != text) {
                shown.push((t, text));
            }
            t += 1.0 / 90.0;
        }
        // The plate never changes again within 1.5 s (unless the activation message is
        // done), and never flips back to a text it just left.
        for w in shown.windows(2) {
            let done = w[0].1.as_ref().is_some_and(|t| t.contains("TAP MENU")) && !w[1].1.as_ref().is_some_and(|t| t.contains("TAP MENU"));
            assert!(w[1].0 - w[0].0 >= PLATE_GAP_S - 0.02 || done, "{:.2} {:?} -> {:.2} {:?}", w[0].0, w[0].1, w[1].0, w[1].1);
        }
        for w in shown.windows(3) {
            assert!(w[0].1 != w[2].1 || w[2].0 - w[0].0 >= 3.0, "flip back: {:?}", w);
        }
        // No more than a few changes in 90 s (the flickering produced one every second).
        assert!(shown.len() <= 12, "{} changes: {shown:#?}", shown.len());
        let at = |time: f64| shown.iter().rev().find(|(t, _)| *t <= time).and_then(|(_, x)| x.clone()).unwrap_or_default();
        assert!(at(270.0).starts_with("RIGHT CONTROLLER: CONNECTION LOST"), "{}", at(270.0));
        assert!(at(284.0).starts_with("BOTH CONTROLLERS"), "{}", at(284.0));
        assert!(at(290.0).starts_with("LEFT CONTROLLER") && at(290.0).contains("HOLD EACH CONTROLLER"), "{}", at(290.0));
        assert!(at(300.0).starts_with("LEFT CONTROLLER") && !at(300.0).contains("TAP MENU"), "{}", at(300.0));
        assert!(at(342.5).starts_with("HOLD EACH CONTROLLER") && !at(342.5).contains("CONNECTION LOST"), "{}", at(342.5));
        assert_eq!(at(349.0), "");
    }

    /// A state flickering every half second does not move the shown text; a change that
    /// holds is shown once the old text has been up for its reading time.
    #[test]
    fn a_flickering_state_does_not_flip_the_text() {
        let mut s = PromptScheduler::default();
        let a = Some("A B C".to_string());
        let b = Some("D E F G".to_string());
        assert_eq!(s.update(0.0, [a.clone(), None]), a);
        for k in 1..40 {
            let t = k as f64 * 0.25;
            let want = if k % 2 == 0 { a.clone() } else { b.clone() };
            assert_eq!(s.update(t, [want, None]), a, "{t}");
        }
        // B held from 10 s: shown once settled (A has been up 10 s by then).
        assert_eq!(s.update(10.0, [b.clone(), None]), a);
        assert_eq!(s.update(10.5, [b.clone(), None]), b);
        // A new text right away is held until B has been up 3 s.
        assert_eq!(s.update(11.0, [a.clone(), None]), b);
        assert_eq!(s.update(13.0, [a.clone(), None]), b);
        assert_eq!(s.update(13.6, [a.clone(), None]), a);
    }
}
