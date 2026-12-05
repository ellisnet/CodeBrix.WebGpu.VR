//! The LOADING DISPLAY: a plain, calm field of one colour over the whole view and, unless the
//! application suppressed it, one short line ("LOADING...") in the middle of it - nothing else.
//! The application (or the session layer for it) asks for it through [`crate::Control::loading`]
//! each frame, with how much of the view the field covers ([`LoadingDisplay::cover`]: it fades in
//! and out by that number); the runtime draws it in its interface pass, over the application's
//! picture, its panels, the controllers in the hand and the fade.
//!
//! WHILE IT IS ASKED FOR (`Control::loading` is `Some`, whatever its cover):
//! * the activation flow waits: no parked controllers, ghosts, arrows, ready cues or central plate
//!   are drawn (a controller could not be lined up with a picture that is not shown), and a tap of a
//!   menu button aligns nothing (taps are captured);
//! * the hold-MENU menu cannot be opened (no ring is shown), and an open menu is closed;
//! * the comfort vignette is not drawn (nothing moves);
//! * the dynamic render scale is held where it was (frames drawn under the field say nothing about
//!   the application's picture);
//! * head tracking, the controllers' tracking and the display go on as always.
//!
//! WHY THE LINE IS WORLD-LOCKED, GENTLY: on a uniform field the line is the only thing that answers
//! a turn of the head. Fixed to the head it would answer nothing, and a view that does not move when
//! the head does is exactly what makes people unwell in a headset. So it hangs in the world
//! [`DISTANCE`] in front, at eye height, and follows the gaze lazily ([`crate::Anchor::FollowGaze`]:
//! it stays put while the gaze is within [`FOLLOW_SLACK_DEGREES`] of it and then turns after it at
//! most [`FOLLOW_TURN_DEGREES`] a second), so it is never lost and never swims with the head. The
//! field itself has no features to swim.

use codebrix_hmd_core::glam::Vec2;

use crate::canvas::Rgba;
use crate::lettering::{Face, draw_block, face_id, measure_block};
use crate::panels::{PanelId, PanelPlacement, Panels, RgbaImage};

/// The line's distance in front of the eyes, metres (chosen: further than the activation plate's
/// 1.2 m; a calm, comfortable reading distance with nothing nearer to compare it with).
pub const DISTANCE: f32 = 2.0;
/// The height of its capital letters, degrees (chosen: easily read, smaller than the plate's 2.4
/// degrees: it asks nothing of the wearer).
pub const LETTER_DEGREES: f32 = 1.8;
/// The line stays put while the gaze is within this many degrees of it.
pub const FOLLOW_SLACK_DEGREES: f32 = 20.0;
/// The fastest it turns after the gaze, degrees a second.
pub const FOLLOW_TURN_DEGREES: f32 = 60.0;
/// The capital height of the line's picture, texels.
const CAP_TEXELS: f32 = 64.0;
/// The picture's margin, texels.
const MARGIN: u32 = 8;

/// The default line.
pub const DEFAULT_TEXT: &str = "LOADING...";

/// What the loading display shows this frame (see the [module documentation](self)).
#[derive(Debug, Clone, PartialEq)]
pub struct LoadingDisplay {
    /// The field's colour, linear RGB (the eye images are sRGB: it is encoded when drawn).
    pub color: [f32; 3],
    /// How much of the view the field covers: 0 (not at all, the application's picture shows
    /// through) to 1 (only the field); the line is drawn at this opacity too.
    pub cover: f32,
    /// The line (`None`: no line, the field alone).
    pub text: Option<String>,
    /// The line's colour (sRGB, straight alpha).
    pub text_color: Rgba,
    /// Hold the dynamic render scale this frame (the application draws nothing of its world under
    /// the field, so its GPU time says nothing).
    pub hold_scale: bool,
}

impl Default for LoadingDisplay {
    /// A dark blue-grey field, fully covering, with "LOADING..." in a soft white.
    fn default() -> Self {
        LoadingDisplay { color: [0.012, 0.014, 0.02], cover: 1.0, text: Some(DEFAULT_TEXT.to_string()), text_color: [225, 228, 235, 255], hold_scale: true }
    }
}

/// The line's picture in `face` (the dot font when `None`): the text on transparent pixels, with a
/// small margin; and its capital height in texels.
pub fn line_picture(face: Face<'_>, text: &str, color: Rgba) -> (RgbaImage, f32) {
    let (w, h) = measure_block(face, text, CAP_TEXELS);
    let (width, height) = (w + 2 * MARGIN, h + 2 * MARGIN);
    let mut img = RgbaImage::filled(width.max(1), height.max(1), [0, 0, 0, 0]);
    draw_block(&mut img, face, text, i64::from(width / 2), i64::from(height / 2), CAP_TEXELS, color);
    // The dot font's capitals are whole scales of 7 rows.
    let cap = if face.is_some() { CAP_TEXELS } else { (crate::lettering::dot_scale(CAP_TEXELS) * crate::text::GLYPH.1 as u32) as f32 };
    (img, cap)
}

/// The loading line's panel in the runtime's interface.
#[derive(Debug, Default)]
pub struct LoadingLine {
    panel: Option<PanelId>,
    /// The line's picture at full opacity, and what it was made of (text, colour, font).
    base: Option<((String, Rgba, u64), RgbaImage)>,
    /// The opacity step shown (of [`OPACITY_STEPS`]).
    shown_step: Option<u32>,
    size: Vec2,
}

/// The line's opacity follows the field's cover in this many steps (its picture is not drawn
/// again for them: only its alpha is scaled).
const OPACITY_STEPS: u32 = 16;

impl LoadingLine {
    /// Shows `display`'s line (or hides it: `None`, no text, or nothing covered), at the
    /// display's cover as its opacity, in `face`.
    pub fn show(&mut self, panels: &mut Panels, face: Face<'_>, display: Option<&LoadingDisplay>) {
        let wanted = display.and_then(|d| d.text.as_deref().filter(|t| !t.is_empty() && d.cover > 0.0).map(|t| (t, d)));
        let Some((text, d)) = wanted else {
            if let Some(id) = self.panel {
                panels.set_visible(id, false);
            }
            return;
        };
        let key = (text.to_string(), d.text_color, face_id(face));
        let mut fresh = false;
        if self.base.as_ref().is_none_or(|(k, _)| *k != key) {
            let (img, cap) = line_picture(face, text, d.text_color);
            let texel = DISTANCE * LETTER_DEGREES.to_radians().tan() / cap;
            self.size = Vec2::new(img.width as f32, img.height as f32) * texel;
            self.base = Some((key, img));
            fresh = true;
        }
        // The line fades with the field, in steps.
        let step = (d.cover.clamp(0.0, 1.0) * OPACITY_STEPS as f32).ceil() as u32;
        if fresh || self.shown_step != Some(step) {
            let base = &self.base.as_ref().expect("made above").1;
            let mut img = base.clone();
            if step < OPACITY_STEPS {
                for px in img.pixels.chunks_exact_mut(4) {
                    px[3] = ((u32::from(px[3]) * step + OPACITY_STEPS / 2) / OPACITY_STEPS) as u8;
                }
            }
            match self.panel {
                Some(id) => panels.update(id, img, None),
                None => {
                    let placement = PanelPlacement::follow_gaze(DISTANCE, 0.0, self.size, FOLLOW_SLACK_DEGREES.to_radians(), FOLLOW_TURN_DEGREES.to_radians());
                    self.panel = Some(panels.create(img, placement));
                }
            }
            self.shown_step = Some(step);
        }
        if let Some(id) = self.panel {
            panels.place(id, PanelPlacement::follow_gaze(DISTANCE, 0.0, self.size, FOLLOW_SLACK_DEGREES.to_radians(), FOLLOW_TURN_DEGREES.to_radians()));
            panels.set_visible(id, true);
        }
    }

    /// The line's panel, once made.
    pub fn panel(&self) -> Option<PanelId> {
        self.panel
    }

    /// The line's size now, metres.
    pub fn size(&self) -> Vec2 {
        self.size
    }
}
