//! The large central plate: the activation flow's text, head-locked in the middle of the
//! view, drawn by the runtime for every application.
//!
//! It shows, through the scheduler of [`super::prompts`], the activation instruction while
//! a controller waits for its menu tap ("HOLD EACH CONTROLLER / WHERE IT IS SHOWN, / THEN
//! TAP MENU") and the outage of controllers whose link was lost; after a refused tap, for
//! [`REFUSAL_SECONDS`] and flashing, what to change ("RIGHT: BRING IT CLOSER / THEN TAP
//! MENU"), replaced at once by a newer one. Not starting is the one thing a player cannot
//! work around, so it is never put in a corner: it is head-locked [`DISTANCE`] in front of
//! the eyes, centred, [`DOWN_DEGREES`] below eye level, letters [`LETTER_DEGREES`] tall,
//! yellow on a dark plate, drawn over the scene. A plate of more than four lines (two
//! messages at once) is drawn at three quarters of that size.

use codebrix_hmd_core::glam::Vec2;

use crate::canvas::Rgba;
use crate::panels::{PanelId, PanelPlacement, Panels, PixelRect, RgbaImage};
use crate::lettering::{Face, draw_block, face_id, measure_block};
use crate::text::GLYPH;

/// Letter height of the plate's text, degrees (chosen: readable at a glance; twice the
/// forest game's score letters).
pub const LETTER_DEGREES: f32 = 2.4;
/// The plate's distance in front of the eyes, metres.
pub const DISTANCE: f32 = 1.2;
/// How far below eye level the plate's centre is, degrees (chosen: central, above the
/// parked controllers, which hang about 25 degrees below).
pub const DOWN_DEGREES: f32 = 6.0;
/// How long a refused tap's hint stays up (flashing), seconds.
pub const REFUSAL_SECONDS: f64 = 3.0;
/// The hint flashes this many times a second (on in even quarter seconds).
const FLASH_STEPS_PER_SECOND: f32 = 4.0;
/// Texels per font pixel.
const SCALE: u32 = 4;
/// The plate's margin, texels.
const PAD: u32 = 10;

const YELLOW: Rgba = [255, 222, 40, 255];
const PLATE: Rgba = [10, 14, 30, 215];

/// The capital height, texels, of the plate's letters in an application's font (finer than the
/// dot font's 28: an outline font needs more texels to stay sharp at the same angular size).
pub const FONT_CAP_TEXELS: f32 = 48.0;
/// The capital height, texels, of the dot font on the plate (7 rows of [`SCALE`]).
const DOT_CAP_TEXELS: f32 = (GLYPH.1 as u32 * SCALE) as f32;
/// The smallest letters the plate shrinks to, as a share of [`LETTER_DEGREES`] (the plate's own
/// rule for more than four lines; a critical hint never gets smaller than that).
pub const SMALLEST_SHARE: f32 = 0.75;

/// The plate's picture in the dot font: yellow letters, centred, on a dark, almost opaque
/// rounded plate.
pub fn plate_picture(message: &str) -> RgbaImage {
    plate_picture_in(None, message).0
}

/// The plate's picture in `face` (the dot font when `None`) and the capital height of its letters
/// in texels: yellow letters, centred, on a dark, almost opaque rounded plate whose margin and
/// corners scale with the letters.
pub fn plate_picture_in(face: Face<'_>, message: &str) -> (RgbaImage, f32) {
    let cap = if face.is_some() { FONT_CAP_TEXELS } else { DOT_CAP_TEXELS };
    let k = cap / DOT_CAP_TEXELS;
    let pad = (PAD as f32 * k).round() as u32;
    let (w, h) = measure_block(face, message, cap);
    let (width, height) = (w + 2 * pad, h + 2 * pad);
    let mut img = RgbaImage::filled(width, height, [0, 0, 0, 0]);
    img.fill_rect(PixelRect { x: 0, y: 0, width, height }, (10.0 * k).round() as u32, PLATE);
    draw_block(&mut img, face, message, i64::from(width / 2), i64::from(height / 2), cap, YELLOW);
    (img, cap)
}

/// The angular share at which a plate of `message` is drawn in `face`: 1, or less when its text
/// in that font is WIDER than the dot font's (the plate never grows beyond the layout the dot font
/// gives the same message, the one the activation flow was tested with), but never below
/// [`SMALLEST_SHARE`] (then the plate is wider: large and readable comes first). The dot font: 1.
pub fn fit_share(face: Face<'_>, message: &str) -> f32 {
    if face.is_none() {
        return 1.0;
    }
    let (dot_w, _) = measure_block(None, message, DOT_CAP_TEXELS);
    let (font_w, _) = measure_block(face, message, FONT_CAP_TEXELS);
    if font_w == 0 {
        return 1.0;
    }
    // Widths in letter heights: the dot font's against the application's.
    let dot = dot_w as f32 / DOT_CAP_TEXELS;
    let font = font_w as f32 / FONT_CAP_TEXELS;
    (dot / font).clamp(SMALLEST_SHARE, 1.0)
}

/// The central plate's panel (see the module documentation).
#[derive(Debug, Default)]
pub struct CentralPlate {
    panel: Option<PanelId>,
    text: Option<String>,
    face: u64,
    size: Vec2,
}

impl CentralPlate {
    /// Shows `text` (`None`: hidden), flashing (four times a second) when `flash`, at
    /// `time` seconds, in the dot font.
    pub fn show(&mut self, panels: &mut Panels, text: Option<&str>, flash: bool, time: f32) {
        self.show_in(panels, None, text, flash, time);
    }

    /// [`show`](Self::show) in `face` (the dot font when `None`): letters [`LETTER_DEGREES`] tall
    /// in either font (three quarters of that for more than four lines, as before), shrunk by
    /// [`fit_share`] where the font's text is wider than the dot font's.
    pub fn show_in(&mut self, panels: &mut Panels, face: Face<'_>, text: Option<&str>, flash: bool, time: f32) {
        let Some(text) = text else {
            if let Some(id) = self.panel {
                panels.set_visible(id, false);
            }
            self.text = None;
            return;
        };
        let lines = if text.lines().count() > 4 { 0.75 } else { 1.0 };
        if self.text.as_deref() != Some(text) || self.face != face_id(face) {
            let (img, cap) = plate_picture_in(face, text);
            let texel = lines * fit_share(face, text) * DISTANCE * LETTER_DEGREES.to_radians().tan() / cap;
            self.size = Vec2::new(img.width as f32, img.height as f32) * texel;
            match self.panel {
                Some(id) => panels.update(id, img, None),
                None => self.panel = Some(panels.create(img, PanelPlacement::head(DISTANCE, 0.0, Vec2::ONE))),
            }
            self.text = Some(text.to_string());
            self.face = face_id(face);
        }
        if let Some(id) = self.panel {
            let down = DISTANCE * DOWN_DEGREES.to_radians().tan();
            panels.place(id, PanelPlacement::head(DISTANCE, down, self.size));
            let on = !flash || (time * FLASH_STEPS_PER_SECOND).floor() as i64 % 2 == 0;
            panels.set_visible(id, on);
        }
    }

    /// The text shown (`None`: hidden).
    pub fn text(&self) -> Option<&str> {
        self.text.as_deref()
    }

    /// The plate's panel, once made.
    pub fn panel(&self) -> Option<PanelId> {
        self.panel
    }

    /// The plate's size now, metres.
    pub fn size(&self) -> Vec2 {
        self.size
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use codebrix_hmd_core::Pose;
    use codebrix_hmd_core::glam::{Quat, Vec3};

    /// The direction (degrees right, degrees up) of a panel's centre from a head at
    /// (0, 1.6, 0) looking along -Z, and its angular width and height (degrees).
    fn angles(panels: &Panels, id: PanelId) -> Option<(f32, f32, f32, f32)> {
        let v = panels.shown().find(|v| v.id == id)?;
        let p = v.world.position - Vec3::new(0.0, 1.6, 0.0);
        let d = p.length();
        let right = p.x.atan2(-p.z).to_degrees();
        let up = (p.y / d).asin().to_degrees();
        Some((right, up, (v.size.x / d).atan().to_degrees(), (v.size.y / d).atan().to_degrees()))
    }

    /// The activation prompt is large and central (never in a corner), and flashes after a
    /// refusal.
    #[test]
    fn the_activation_prompt_is_large_and_central() {
        let mut panels = Panels::new();
        let mut plate = CentralPlate::default();
        let head = Pose::new(Quat::IDENTITY, Vec3::new(0.0, 1.6, 0.0));
        plate.show(&mut panels, Some("HOLD EACH CONTROLLER\nWHERE IT IS SHOWN,\nTHEN TAP MENU"), false, 1.0);
        panels.resolve(&head, [None, None]);
        assert!(plate.text().is_some_and(|t| t.starts_with("HOLD")));
        let id = plate.panel().unwrap();
        let (right, up, w, h) = angles(&panels, id).unwrap();
        assert!(right.abs() < 0.5 && (up + DOWN_DEGREES).abs() < 0.5, "{right} {up}");
        // Three lines of letters 2.4 degrees tall: the panel at least 7 degrees high.
        assert!(h > 7.0 && w > 20.0, "{w} x {h}");
        // A refusal's hint flashes: hidden half the time.
        let mut visible = |t: f32| {
            plate.show(&mut panels, Some("RIGHT: BRING IT CLOSER\nTHEN TAP MENU"), true, t);
            panels.resolve(&head, [None, None]);
            angles(&panels, id).is_some()
        };
        let shown: usize = (0..20).filter(|k| visible(2.0 + *k as f32 * 0.0625)).count();
        assert!((8..=12).contains(&shown), "{shown} of 20");
        // Gone once nothing is due.
        plate.show(&mut panels, None, false, 5.0);
        panels.resolve(&head, [None, None]);
        assert!(angles(&panels, id).is_none());
    }
}
