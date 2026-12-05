//! ABI 1.4: the session's LOADING DISPLAY (`cbhmd_loading_begin`, `_end`, `_state`), the
//! application's font for the library's own text (`cbhmd_interface_font_set`) and a variable font's
//! axes (`cbhmd_font_axes`). The behaviour is `codebrix_hmd_session::loading` and
//! `codebrix_hmd_session::lettering`; this module only crosses the boundary.

use codebrix_hmd_session::fonts::{self, FontRef};
use codebrix_hmd_session::lettering::FontLettering;
use codebrix_hmd_session::{Command, LoadingCommand, LoadingOptions as SessionLoadingOptions};

use crate::types::Zeroable;
use crate::{Fail, Outcome, guard, handle, read_in, session, status, text_in, write_out};

/// `CbhmdLoadingOptions` (input; 48 bytes): how the loading display looks and fades.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct LoadingOptions {
    /// The struct's size.
    pub size: u32,
    /// Bit 0: show the line (else the field alone); bit 1: the line is the default "LOADING..."
    /// (`text` is ignored).
    pub flags: u32,
    /// The field's colour, linear RGB.
    pub color: [f32; 3],
    /// The line's colour, sRGB bytes, straight alpha.
    pub text_color: [u8; 4],
    /// Seconds to cover the world (0: at once; a session's first frame is always covered at once).
    pub fade_in: f32,
    /// Seconds to uncover it at the end (0: at once).
    pub fade_out: f32,
    /// The line, UTF-8 (`text_len` bytes; at most 200).
    pub text: *const u8,
    /// Its length.
    pub text_len: u32,
    /// Padding.
    pub pad: u32,
}

// SAFETY: plain old data; an all-zero value is valid (a null pointer with length 0).
unsafe impl Zeroable for LoadingOptions {}

/// `CbhmdLoadingState` (output; 72 bytes): the loading state as the last frame left it.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LoadingState {
    /// The struct's size.
    pub size: u32,
    /// 0 idle, 1 fading in, 2 loading, 3 warming, 4 fading out.
    pub phase: u32,
    /// How much of the view the field covers, 0 to 1.
    pub cover: f32,
    /// 0 no end asked for, 1 an end when ready, 2 an end now.
    pub end: u32,
    /// Seconds since the display was asked for (0 while idle).
    pub seconds: f64,
    /// Models known to the scene.
    pub models: u32,
    /// Of those, the models made or failed.
    pub models_done: u32,
    /// Instances waiting for a model still being made.
    pub instances_waiting: u32,
    /// Levels of detail waiting for a model still being made.
    pub lods_waiting: u32,
    /// Warming frames (of the current or last loading).
    pub warm_frames: u32,
    /// Pipelines made while warming (of the current or last loading).
    pub warm_pipelines: u32,
    /// Late frames while the display was up, over the session (as `missed_frames` of the
    /// statistics: a frame at least one refresh late counts once, however late it was).
    pub missed_while_up: u64,
    /// Loadings completed in this session.
    pub completed: u32,
    /// Padding.
    pub pad: u32,
    /// Seconds the last completed loading took from its begin to its fade-out.
    pub last_seconds: f64,
}

/// `CbhmdFontAxis` (output; 20 bytes): one axis of a variable font.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FontAxis {
    /// The axis tag's four characters, first in the lowest byte ("wght").
    pub tag: u32,
    /// The smallest value (user units).
    pub min: f32,
    /// The default instance's value.
    pub default: f32,
    /// The largest value.
    pub max: f32,
    /// Bit 0: hidden from users by the font.
    pub flags: u32,
}

/// The session's loading options from the C struct.
///
/// # Safety
///
/// `o.text` is null (length 0) or has `o.text_len` readable bytes.
pub(crate) unsafe fn loading_options_in(o: &LoadingOptions) -> Result<SessionLoadingOptions, Fail> {
    // SAFETY: the caller's contract.
    let text = unsafe { text_in(o.text, o.text_len, "the loading line") }?;
    let line = match (o.flags & 1 != 0, o.flags & 2 != 0) {
        (false, _) => None,
        (true, true) => Some(codebrix_hmd_session::codebrix_hmd_runtime::activation::loading::DEFAULT_TEXT.to_string()),
        (true, false) => Some(text.to_string()),
    };
    let options = SessionLoadingOptions { color: o.color, text: line, text_color: o.text_color, fade_in: o.fade_in, fade_out: o.fade_out };
    options.validate().map_err(Fail::arg)?;
    Ok(options)
}

/// #123. Shows the LOADING DISPLAY (a command, in the order of the calling thread's commands, so
/// everything sent after it is loaded under it): a field of one colour over the whole view and,
/// with `flags` bit 0, one line. Meanwhile the world is not drawn, models load unpaced, the
/// frame loop may spend 50 ms a frame applying commands instead of 1 ms (frames may be late under
/// the field; tracking and the display go on), the activation flow waits and the menu cannot be
/// opened. A begin
/// while one is up changes its look and asks for loading again.
///
/// # Safety
///
/// `s` live; `o` with its `size` set (its `text` readable for `text_len` bytes).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_loading_begin(s: *mut super::CbhmdSession, o: *const LoadingOptions) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let options = unsafe { read_in(o, "the loading options") }?;
        // SAFETY: as above.
        let options = unsafe { loading_options_in(&options) }?;
        // SAFETY: as above.
        unsafe { session(s) }?.command(Command::Loading(LoadingCommand::Begin(options)))?;
        Ok(status::OK)
    })
}

/// #124. Ends the loading display (a command): `mode` 0 once everything requested before this
/// call is ready (models made or failed, levels of detail made, instances' waiting commands
/// replayed), 1 at once. Either way what stalls on first use is warmed under the field first; then
/// it fades out. `LoadingReady` and `LoadingEnded` events follow.
///
/// # Safety
///
/// `s` live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_loading_end(s: *mut super::CbhmdSession, mode: u32) -> i32 {
    guard(|| {
        let when_ready = match mode {
            0 => true,
            1 => false,
            m => return Err(Fail::arg(format!("mode {m} must be 0 (when everything is ready) or 1 (now)"))),
        };
        // SAFETY: the caller's contract.
        unsafe { session(s) }?.command(Command::Loading(LoadingCommand::End { when_ready }))?;
        Ok(status::OK)
    })
}

/// #125. The loading state as the last frame left it.
///
/// # Safety
///
/// `s` live; `out` with its `size` set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_loading_state(s: *mut super::CbhmdSession, out: *mut LoadingState) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let r = *unsafe { session(s) }?.shared().loading.lock().unwrap_or_else(|e| e.into_inner());
        let state = LoadingState {
            size: std::mem::size_of::<LoadingState>() as u32,
            phase: r.phase as u32,
            cover: r.cover,
            end: r.end,
            seconds: r.seconds,
            models: r.readiness.models,
            models_done: r.readiness.models_done,
            instances_waiting: r.readiness.instances_waiting,
            lods_waiting: r.readiness.lods_waiting,
            warm_frames: r.warm_frames,
            warm_pipelines: r.warm_pipelines,
            missed_while_up: r.missed_while_up,
            completed: r.completed,
            pad: 0,
            last_seconds: r.last_seconds,
        };
        // SAFETY: as above.
        unsafe { write_out(out, &state, "the loading state") }?;
        Ok(status::OK)
    })
}

/// #126. The font of the library's OWN text - the activation plate, refusal hints, connection
/// messages, the hold-MENU menu, the hold ring's words, the loading line (a command): a font made
/// with `cbhmd_font_create` (at the location of its design space it was made with), or 1 (the
/// built-in dot font, the default) to go back. Layout follows the real text in that font: the
/// plate's letters keep their angular size (shrunk to at most three quarters where the font's text
/// is wider than the dot font's), menu entries and titles are filled by measuring.
///
/// # Safety
///
/// `s` live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_interface_font_set(s: *mut super::CbhmdSession, font: u64) -> i32 {
    guard(|| {
        let lettering = lettering_of(font)?;
        // SAFETY: the caller's contract.
        unsafe { session(s) }?.command(Command::InterfaceFont(lettering))?;
        Ok(status::OK)
    })
}

/// The library's own text in font `font` (a `cbhmd_font_create` handle; the dot font's handle: None).
pub(crate) fn lettering_of(font: u64) -> Result<Option<codebrix_hmd_session::codebrix_hmd_runtime::LetteringRef>, Fail> {
    match fonts::get(handle(font)) {
        Some(FontRef::Dot) => Ok(None),
        Some(FontRef::Font(f, _)) => Ok(Some(codebrix_hmd_session::codebrix_hmd_runtime::LetteringRef(std::sync::Arc::new(FontLettering::new(f))))),
        None => Err(Fail::new(status::INVALID_HANDLE, format!("font handle {font:#x} is not a live font"))),
    }
}

/// #127. A font's variation axes (none for the dot font or a font that is not variable): up to
/// `cap` written to `out`, the count to `count`; too small a buffer is `BUFFER_TOO_SMALL` with the
/// count needed.
///
/// # Safety
///
/// `out` has `cap` writable entries (or is null with 0); `count` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_font_axes(font: u64, out: *mut FontAxis, cap: u32, count: *mut u32) -> i32 {
    guard(|| -> Outcome {
        if count.is_null() {
            return Err(Fail::arg("count is null"));
        }
        let axes = match fonts::get(handle(font)) {
            Some(FontRef::Dot) => Vec::new(),
            Some(FontRef::Font(f, _)) => f.axes(),
            None => return Err(Fail::new(status::INVALID_HANDLE, format!("font handle {font:#x} is not a live font"))),
        };
        // SAFETY: the caller's contract.
        unsafe { count.write(axes.len() as u32) };
        if axes.len() > cap as usize || (!axes.is_empty() && out.is_null()) {
            return Err(Fail::new(status::BUFFER_TOO_SMALL, format!("the buffer holds {cap} axes; {} are needed", axes.len())));
        }
        for (i, a) in axes.iter().enumerate() {
            let v = FontAxis { tag: u32::from_le_bytes(a.tag), min: a.min, default: a.default, max: a.max, flags: u32::from(a.hidden) };
            // SAFETY: `i < cap` entries are writable.
            unsafe { out.add(i).write(v) };
        }
        Ok(status::OK)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Event, Frame, HeadlessOptions, Pose, ScriptedFrame, SessionOptions, Vec3, Vec4};
    use crate::types_scene::FontVariation;
    use crate::{cbhmd_events_poll, cbhmd_headless_step, cbhmd_last_error, cbhmd_session_close, cbhmd_session_open_headless, CbhmdSession};
    use std::mem::{offset_of, size_of};

    fn last_error() -> String {
        let mut buf = [0u8; 1024];
        let mut len = 0u32;
        // SAFETY: a writable buffer of its length.
        unsafe { crate::cbhmd_last_error(buf.as_mut_ptr(), buf.len() as u32, &mut len) };
        String::from_utf8_lossy(&buf[..len as usize]).to_string()
    }

    /// A headless session without a GPU, opened with the loading display up when `loading`.
    fn headless(loading: Option<&LoadingOptions>) -> *mut CbhmdSession {
        let mut base = SessionOptions::zeroed();
        base.size = size_of::<SessionOptions>() as u32;
        base.render_scale_mode = 1;
        base.dyn_min = 0.7;
        base.dyn_max = 1.4;
        base.dyn_start = 1.0;
        base.dyn_target_ms = 4.6;
        base.late_latch_ms = 5.5;
        base.calibrated_eye_height = 1.6;
        base.msaa = 1;
        base.max_anisotropy = 1;
        base.controllers = 1;
        base.loading_at_start = loading.map_or(std::ptr::null(), |l| l as *const LoadingOptions);
        let options = HeadlessOptions { size: size_of::<HeadlessOptions>() as u32, optics: 1, base: &base, ..HeadlessOptions::zeroed() };
        let mut s = std::ptr::null_mut();
        // SAFETY: valid pointers; profile length 0: the synthetic headset.
        let st = unsafe { cbhmd_session_open_headless(&options, std::ptr::null(), 0, &mut s) };
        assert_eq!(st, status::OK, "{}", last_error());
        s
    }

    fn scripted() -> ScriptedFrame {
        let mut f = ScriptedFrame::zeroed();
        f.size = size_of::<ScriptedFrame>() as u32;
        f.flags = 1;
        f.head_room = Pose { orientation: Vec4 { x: 0.0, y: 0.0, z: 0.0, w: 1.0 }, position: Vec3::default() };
        f
    }

    fn step(s: *mut CbhmdSession, f: &ScriptedFrame) -> Frame {
        let mut out = Frame { size: size_of::<Frame>() as u32, ..Frame::default() };
        // SAFETY: valid pointers.
        assert_eq!(unsafe { cbhmd_headless_step(s, f, &mut out) }, status::OK, "{}", last_error());
        out
    }

    fn events(s: *mut CbhmdSession) -> Vec<Event> {
        let mut buf = vec![Event::zeroed(); 1024];
        let mut n = 0u32;
        // SAFETY: valid pointers.
        assert_eq!(unsafe { cbhmd_events_poll(s, buf.as_mut_ptr(), buf.len() as u32, &mut n) }, status::OK);
        buf.truncate(n as usize);
        buf
    }

    fn state(s: *mut CbhmdSession) -> LoadingState {
        let mut out = LoadingState { size: size_of::<LoadingState>() as u32, ..LoadingState::default() };
        // SAFETY: valid pointers.
        assert_eq!(unsafe { cbhmd_loading_state(s, &mut out) }, status::OK);
        out
    }

    /// A session opened with the loading display up shows it from its first frame; while it is up
    /// a parked controller's tap aligns nothing and a held menu button opens no menu; an end when
    /// ready warms (nothing, without a GPU), fades out and reports Ready then Ended once each; then
    /// the activation flow and the menu are back.
    #[test]
    fn the_loading_display_withholds_activation_and_the_menu_and_reports_its_end() {
        let line = b"LOADING THE FOREST";
        let options = LoadingOptions { size: size_of::<LoadingOptions>() as u32, flags: 1, color: [1.0, 0.9, 0.8], text_color: [40, 40, 40, 255], fade_in: 0.0, fade_out: 0.2, text: line.as_ptr(), text_len: line.len() as u32, pad: 0 };
        let s = headless(Some(&options));
        let mut f = scripted();
        let first = step(s, &f);
        assert_eq!(first.frame, 1);
        assert_eq!(first.flags & 128, 128, "the first frame is the loading display");
        let st = state(s);
        assert_eq!((st.phase, st.cover, st.end), (2, 1.0, 0));
        // A parked controller tapped, and the other's menu button held for 2.3 s: nothing.
        f.hands[0].status = 2;
        f.hands[0].flags = 1;
        f.hands[1].status = 3;
        f.hands[1].flags = 1;
        for k in 0..210 {
            f.hands[0].buttons = u32::from(k % 40 < 5);
            f.hands[1].buttons = 1;
            let fr = step(s, &f);
            assert_eq!(fr.flags & 4, 0, "no menu while loading");
        }
        f.hands[1].buttons = 0;
        f.hands[0].buttons = 0;
        step(s, &f);
        let during = events(s);
        assert!(!during.iter().any(|e| matches!(e.kind, 2 | 4 | 16)), "no alignment, refusal or menu while loading: {:?}", during.iter().map(|e| e.kind).collect::<Vec<_>>());
        // The end, when ready.
        // SAFETY: a live session.
        assert_eq!(unsafe { cbhmd_loading_end(s, 0) }, status::OK);
        let mut flags = Vec::new();
        for _ in 0..40 {
            flags.push(step(s, &f).flags & 128);
        }
        assert!(flags.contains(&128) && *flags.last().unwrap() == 0, "the display goes after its fade: {flags:?}");
        let kinds: Vec<u32> = events(s).iter().map(|e| e.kind).filter(|k| *k == 29 || *k == 30).collect();
        assert_eq!(kinds, vec![29, 30], "LoadingReady then LoadingEnded, once each");
        let st = state(s);
        assert_eq!((st.phase, st.completed), (0, 1));
        // Back: a hold opens the menu.
        f.hands[1].buttons = 1;
        for _ in 0..210 {
            step(s, &f);
        }
        f.hands[1].buttons = 0;
        assert_eq!(step(s, &f).flags & 4, 4, "the menu opens again once loading is over");
        // SAFETY: the session is not used afterwards.
        assert_eq!(unsafe { cbhmd_session_close(s) }, status::OK);
    }

    /// A variable font is made at a location of its design space through the C interface, its axes
    /// read; refusals say why; the library's own text takes it.
    #[test]
    fn a_variable_font_is_made_at_a_location_and_given_to_the_librarys_own_text() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/assets/fonts/Doto/Doto-VariableFont_ROND,wght.ttf");
        let Ok(bytes) = std::fs::read(path) else {
            eprintln!("SKIPPED: the Doto test font is not in this tree");
            return;
        };
        let tag = |t: &[u8; 4]| u32::from_le_bytes(*t);
        let create = |vars: &[FontVariation]| -> (i32, u64) {
            let mut h = 0u64;
            // SAFETY: valid pointers and lengths.
            let st = unsafe { crate::scene_api::cbhmd_font_create(bytes.as_ptr(), bytes.len() as u32, 0, std::ptr::null(), 0, vars.as_ptr(), vars.len() as u32, &mut h) };
            (st, h)
        };
        let (st, black) = create(&[FontVariation { tag: tag(b"wght"), value: 900.0 }, FontVariation { tag: tag(b"ROND"), value: 0.0 }]);
        assert_eq!(st, status::OK, "{}", last_error());
        let mut count = 0u32;
        // SAFETY: valid pointers.
        assert_eq!(unsafe { cbhmd_font_axes(black, std::ptr::null_mut(), 0, &mut count) }, status::BUFFER_TOO_SMALL);
        let mut axes = vec![FontAxis::default(); count as usize];
        // SAFETY: as above.
        assert_eq!(unsafe { cbhmd_font_axes(black, axes.as_mut_ptr(), count, &mut count) }, status::OK);
        assert!(axes.iter().any(|a| a.tag == tag(b"wght") && a.min <= 100.0 && a.max >= 900.0), "{axes:?}");
        assert!(axes.iter().any(|a| a.tag == tag(b"ROND")));
        let (st, _) = create(&[FontVariation { tag: tag(b"wdth"), value: 100.0 }]);
        assert_eq!(st, status::INVALID_ARGUMENT);
        assert!(last_error().contains("no variation axis \"wdth\""), "{}", last_error());
        let (st, _) = create(&[FontVariation { tag: tag(b"wght"), value: 2000.0 }]);
        assert_eq!(st, status::INVALID_ARGUMENT);
        assert!(last_error().contains("outside its range"));
        let s = headless(None);
        // SAFETY: a live session and font.
        assert_eq!(unsafe { cbhmd_interface_font_set(s, black) }, status::OK);
        let f = scripted();
        step(s, &f);
        let log: Vec<String> = events(s).iter().filter(|e| e.kind == 27).map(|e| String::from_utf8_lossy(&e.text[..e.text_len as usize]).to_string()).collect();
        assert!(log.iter().any(|l| l.contains("the application's font Doto")), "{log:?}");
        // SAFETY: as above.
        assert_eq!(unsafe { cbhmd_interface_font_set(s, 0x0A00_0000_dead_beef) }, status::INVALID_HANDLE);
        // SAFETY: the session is not used afterwards.
        assert_eq!(unsafe { cbhmd_session_close(s) }, status::OK);
        let _ = cbhmd_last_error;
    }

    #[test]
    fn layouts_match_the_header() {
        assert_eq!(size_of::<LoadingOptions>(), 48);
        assert_eq!(offset_of!(LoadingOptions, color), 8);
        assert_eq!(offset_of!(LoadingOptions, text_color), 20);
        assert_eq!(offset_of!(LoadingOptions, fade_out), 28);
        assert_eq!(offset_of!(LoadingOptions, text), 32);
        assert_eq!(offset_of!(LoadingOptions, text_len), 40);
        assert_eq!(size_of::<LoadingState>(), 72);
        assert_eq!(offset_of!(LoadingState, seconds), 16);
        assert_eq!(offset_of!(LoadingState, models), 24);
        assert_eq!(offset_of!(LoadingState, missed_while_up), 48);
        assert_eq!(offset_of!(LoadingState, completed), 56);
        assert_eq!(offset_of!(LoadingState, last_seconds), 64);
        assert_eq!(size_of::<FontAxis>(), 20);
    }
}
