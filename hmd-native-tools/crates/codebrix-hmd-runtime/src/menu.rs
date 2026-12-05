//! The hold-MENU menu, drawn and handled by the runtime; the application supplies its own
//! entries and is told which was chosen.
//!
//! The application's entries are data ([`MenuSetup`]).
//!
//! # Behaviour
//!
//! * A menu-button HOLD past a tap (on either controller) fills a ring in front of the eyes
//!   (40 steps; full [`crate::input::MENU_HOLD_FILL`] after the tap time) and opens the
//!   menu at its completion: the title and the entries 2 m in front of the eyes at eye
//!   height, along the gaze's heading, entries 1.44 x 0.36 m and 0.42 m apart (about 41 x
//!   10 degrees: easy to hit with the pointer; letters about 4 degrees tall), RESUME
//!   highlighted (else the first entry).
//! * A thumbstick (either hand; the one pushed further) moves the highlight one entry per
//!   push: armed below 0.3, moves above 0.6. A ready controller's ray highlights the entry
//!   it comes onto (a ray resting on one does not fight the stick); the rays are drawn while
//!   the menu is open.
//! * The trigger (either hand) at 0.7 or more chooses the highlighted entry, once it has
//!   been below 0.3 since the menu opened or since the last choice (a trigger already held
//!   when the menu opens does not choose).
//! * A tap of a menu button, or another completed hold, closes it without a choice.
//! * The built-in entries act in the runtime: RESUME closes, REALIGN parks every
//!   controller for a new activation, RECENTRE recentres (see [`crate::activation`]). Every
//!   choice closes the menu. Every opening, move, close and choice is a
//!   [`crate::RuntimeEvent`], so that the application pauses its world and plays its sounds.
//!
//! While it is open, menu-button taps are taken by the menu (they close it) instead of
//! aligning controllers.

use codebrix_hmd_core::Pose;
use codebrix_hmd_core::glam::{Vec2, Vec3};

use crate::canvas::Rgba;
use crate::lettering::{Face, LetteringRef, draw_block, face_id, fit_cap};
use crate::panels::{PanelId, PanelPlacement, Panels, PixelRect, RgbaImage};
use crate::playspace::{heading_forward, heading_of};

/// The id of the built-in entry RESUME (closes the menu).
pub const RESUME: i32 = -1;
/// The id of the built-in entry REALIGN (parks every controller for a new activation).
pub const REALIGN: i32 = -2;
/// The id of the built-in entry RECENTRE (straight ahead and the floor re-calibrated).
pub const RECENTRE: i32 = -3;

/// Steps of the hold ring (its picture is drawn again only when the step changes).
pub const RING_STEPS: f32 = 40.0;
/// A stick deflection below this arms the next highlight move.
const STICK_ARM: f32 = 0.3;
/// A stick deflection above this moves the highlight (once per push).
const STICK_MOVE: f32 = 0.6;
/// A trigger below this arms the next choice.
const TRIGGER_ARM: f32 = 0.3;
/// A trigger at or above this chooses.
const TRIGGER_CHOOSE: f32 = 0.7;
/// The menu's distance in front of the eyes, metres.
const DISTANCE: f32 = 2.0;
/// An entry's size, metres.
const ITEM_SIZE: Vec2 = Vec2::new(1.44, 0.36);
/// The distance between two entries' centres, metres.
const ITEM_STEP: f32 = 0.42;
/// The first entry's centre above eye level, metres.
const FIRST_ITEM_UP: f32 = 0.52;
/// The title's size and its centre above eye level, metres.
const TITLE_SIZE: Vec2 = Vec2::new(1.8, 0.675);
const TITLE_UP: f32 = 1.05;

const WHITE: Rgba = [255, 255, 255, 255];
const YELLOW: Rgba = [255, 222, 40, 255];
const GREEN: Rgba = [120, 255, 120, 255];
const PLATE: Rgba = [10, 14, 30, 215];
const NAVY: Rgba = [18, 28, 72, 240];
const BLACK: Rgba = [0, 0, 0, 255];

/// One entry of the menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuEntry {
    /// Its id: [`RESUME`], [`REALIGN`], [`RECENTRE`] for the built-ins, 0 or more for the
    /// application's own.
    pub id: i32,
    /// What it says (the built-ins say their names).
    pub label: String,
}

impl MenuEntry {
    /// An entry of the application (`id` 0 or more).
    pub fn new(id: i32, label: &str) -> Self {
        Self { id, label: label.to_string() }
    }

    /// A built-in entry by its id ([`RESUME`], [`REALIGN`], [`RECENTRE`]); `None` for
    /// another id.
    pub fn built_in(id: i32) -> Option<Self> {
        let label = match id {
            RESUME => "RESUME",
            REALIGN => "REALIGN",
            RECENTRE => "RECENTRE",
            _ => return None,
        };
        Some(Self { id, label: label.to_string() })
    }
}

/// What the menu holds and whether it may open: set by the application
/// ([`crate::Control::menu`]).
#[derive(Debug, Clone, PartialEq)]
pub struct MenuSetup {
    /// The entries, top to bottom.
    pub entries: Vec<MenuEntry>,
    /// The title ("MENU" by default; the forest game says "GAME MENU").
    pub title: String,
    /// The line under the title ("STICK OR POINT,\nTRIGGER: CHOOSE" by default).
    pub hint: String,
    /// Whether a completed hold opens the menu (an open menu is closed when this turns
    /// off).
    pub enabled: bool,
}

impl Default for MenuSetup {
    /// The three built-ins (RESUME, REALIGN, RECENTRE), title "MENU", enabled.
    fn default() -> Self {
        Self {
            entries: [RESUME, REALIGN, RECENTRE].iter().filter_map(|id| MenuEntry::built_in(*id)).collect(),
            title: "MENU".to_string(),
            hint: "STICK OR POINT,\nTRIGGER: CHOOSE".to_string(),
            enabled: true,
        }
    }
}

/// What the menu needs from one frame's input.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MenuInput {
    /// A menu-button hold completed this frame (either controller).
    pub hold_completed: bool,
    /// A captured menu-button tap this frame (either controller).
    pub tap: bool,
    /// The thumbstick's forward deflection of the controller pushed further, -1 to 1.
    pub stick: f32,
    /// The entry a ready controller's ray points at (id), if any.
    pub pointed: Option<i32>,
    /// The larger of the two triggers, 0 to 1.
    pub trigger: f32,
}

/// What the menu did this frame (in order).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuOutcome {
    /// It opened.
    Opened,
    /// The highlight moved to this entry.
    Moved(i32),
    /// This entry was chosen (the menu closes with it).
    Chosen(i32),
    /// It closed.
    Closed,
}

/// The menu's state; see the [module documentation](self).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Menu {
    /// Open: the index of the highlighted entry.
    selected: Option<usize>,
    stick_armed: bool,
    trigger_armed: bool,
    last_pointed: Option<i32>,
}

impl Menu {
    /// Whether it is open.
    pub fn is_open(&self) -> bool {
        self.selected.is_some()
    }

    /// The highlighted entry's id while open.
    pub fn highlighted(&self, setup: &MenuSetup) -> Option<i32> {
        self.selected.and_then(|i| setup.entries.get(i)).map(|e| e.id)
    }

    /// Closes it (no choice); returns whether it was open.
    pub fn close(&mut self) -> bool {
        let was = self.is_open();
        self.selected = None;
        self.last_pointed = None;
        was
    }

    /// One frame. Returns what happened, in order.
    pub fn step(&mut self, setup: &MenuSetup, input: &MenuInput) -> Vec<MenuOutcome> {
        let mut out = Vec::new();
        let usable = setup.enabled && !setup.entries.is_empty();
        let Some(mut selected) = self.selected else {
            if usable && input.hold_completed {
                self.selected = Some(setup.entries.iter().position(|e| e.id == RESUME).unwrap_or(0));
                self.stick_armed = input.stick.abs() < STICK_ARM;
                // A trigger already held does not choose: it must be released first.
                self.trigger_armed = input.trigger < TRIGGER_ARM;
                self.last_pointed = None;
                out.push(MenuOutcome::Opened);
            }
            return out;
        };
        if !usable || input.hold_completed || input.tap {
            self.close();
            out.push(MenuOutcome::Closed);
            return out;
        }
        selected = selected.min(setup.entries.len() - 1);
        if input.stick.abs() < STICK_ARM {
            self.stick_armed = true;
        }
        let mut moved = None;
        if self.stick_armed && input.stick.abs() > STICK_MOVE {
            self.stick_armed = false;
            moved = Some(if input.stick > 0.0 { selected.saturating_sub(1) } else { (selected + 1).min(setup.entries.len() - 1) });
        }
        // Pointing selects when the ray comes onto an entry (so a ray resting on one does
        // not fight the stick).
        if input.pointed != self.last_pointed
            && let Some(p) = input.pointed
            && let Some(k) = setup.entries.iter().position(|e| e.id == p)
        {
            moved = Some(k);
        }
        self.last_pointed = input.pointed;
        if let Some(m) = moved
            && m != selected
        {
            selected = m;
            out.push(MenuOutcome::Moved(setup.entries[m].id));
        }
        self.selected = Some(selected);
        if input.trigger < TRIGGER_ARM {
            self.trigger_armed = true;
        }
        if self.trigger_armed && input.trigger >= TRIGGER_CHOOSE {
            self.trigger_armed = false;
            out.push(MenuOutcome::Chosen(setup.entries[selected].id));
            self.close();
            out.push(MenuOutcome::Closed);
        }
        out
    }
}

/// The hold ring's picture at `progress` (0 to 1): a dark disc, a ring filling clockwise
/// from the top in yellow over grey, "KEEP HOLDING" in white (the dot font).
pub fn ring_picture(progress: f32) -> RgbaImage {
    ring_picture_in(None, progress)
}

/// [`ring_picture`] with its words in `face` (the dot font when `None`): inside the ring, no
/// larger than the dot font's (capitals 28 pixels).
pub fn ring_picture_in(face: Face<'_>, progress: f32) -> RgbaImage {
    let mut img = RgbaImage::filled(256, 256, [0, 0, 0, 0]);
    img.draw_ring(128.0, 128.0, 0.0, 125.0, 1.0, [8, 10, 24, 200], [8, 10, 24, 200]);
    img.draw_ring(128.0, 128.0, 84.0, 119.0, progress, YELLOW, [90, 90, 100, 255]);
    let words = "KEEP\nHOLDING";
    let cap = fit_cap(face, words, 168, 100, 28.0);
    draw_block(&mut img, face, words, 128, 128, cap, WHITE);
    img
}

/// An entry's picture: white letters on navy; highlighted, black letters "> LABEL <" on
/// yellow (the dot font).
pub fn item_picture(label: &str, selected: bool) -> RgbaImage {
    item_picture_in(None, label, selected)
}

/// [`item_picture`] in `face` (the dot font when `None`): the label as large as fits the entry
/// (capitals at most 140 pixels, the dot font's largest), measured in that font.
pub fn item_picture_in(face: Face<'_>, label: &str, selected: bool) -> RgbaImage {
    let (w, h) = (1024u32, 256u32);
    let mut img = RgbaImage::filled(w, h, [0, 0, 0, 0]);
    let full = PixelRect { x: 0, y: 0, width: w, height: h };
    img.fill_rect(full, 36, if selected { YELLOW } else { NAVY });
    img.stroke_rect(full, 10, 36, WHITE);
    let label = if selected { format!("> {label} <") } else { label.to_string() };
    let cap = fit_cap(face, &label, w - 80, h - 70, 140.0);
    draw_block(&mut img, face, &label, i64::from(w / 2), i64::from(h / 2), cap, if selected { BLACK } else { WHITE });
    img
}

/// The title's picture: the title in white and the hint in green on a dark plate (the dot
/// font).
pub fn title_picture(title: &str, hint: &str) -> RgbaImage {
    title_picture_in(None, title, hint)
}

/// [`title_picture`] in `face` (the dot font when `None`): each text as large as fits its part
/// (capitals at most 91 and 56 pixels, the dot font's largest there), measured in that font.
pub fn title_picture_in(face: Face<'_>, title: &str, hint: &str) -> RgbaImage {
    let (w, h) = (1024u32, 384u32);
    let mut img = RgbaImage::filled(w, h, [0, 0, 0, 0]);
    img.fill_rect(PixelRect { x: 0, y: 0, width: w, height: h }, 36, PLATE);
    let title_cap = fit_cap(face, title, w - 80, 150, 91.0);
    let hint_cap = fit_cap(face, hint, w - 80, 180, 56.0);
    draw_block(&mut img, face, title, 512, 75, title_cap, WHITE);
    draw_block(&mut img, face, hint, 512, 260, hint_cap, GREEN);
    img
}

/// The menu's and the hold ring's panels (see the [module documentation](self)).
#[derive(Debug, Default)]
pub struct MenuPanels {
    /// The open menu's panels: title, then one per entry; with the entries they were made
    /// for and the highlighted index drawn.
    open: Option<OpenPanels>,
    ring: Option<PanelId>,
    ring_step: Option<u32>,
    /// The font the pictures were drawn in ([`face_id`]).
    face: u64,
}

#[derive(Debug)]
struct OpenPanels {
    title: PanelId,
    items: Vec<PanelId>,
    setup: MenuSetup,
    selected: Option<usize>,
    /// The play space's floor height ([`Panels::floor`]) the menu was placed at: a menu open
    /// while the application changes the altitude moves with it (it is placed in the world
    /// at opening).
    floor: f32,
}

impl MenuPanels {
    /// Brings the panels up to date: the ring at `hold` (`None`: hidden), the menu as
    /// `menu` and `setup` say, laid out for a head at `head` (world) when it opens.
    pub fn update(&mut self, panels: &mut Panels, menu: &Menu, setup: &MenuSetup, head: &Pose, hold: Option<f32>) {
        self.update_in(panels, None, menu, setup, head, hold);
    }

    /// [`update`](Self::update) with the text in `lettering`'s font (the dot font when `None`);
    /// a change of font draws what is shown again.
    pub fn update_in(&mut self, panels: &mut Panels, lettering: Option<&LetteringRef>, menu: &Menu, setup: &MenuSetup, head: &Pose, hold: Option<f32>) {
        let face_changed = face_id(lettering) != self.face;
        self.face = face_id(lettering);
        // The hold ring, 40 steps.
        let step = hold.map(|p| (p * RING_STEPS).floor() as u32);
        if step != self.ring_step || (face_changed && step.is_some()) {
            if let Some(s) = step {
                let img = ring_picture_in(lettering, s as f32 / RING_STEPS);
                match self.ring {
                    Some(id) => panels.update(id, img, None),
                    None => self.ring = Some(panels.create(img, PanelPlacement::head(1.6, 0.0, Vec2::new(0.85, 0.85)))),
                }
            }
            self.ring_step = step;
        }
        if let Some(id) = self.ring {
            panels.set_visible(id, step.is_some());
        }
        // The menu.
        let rebuild = self.open.as_ref().is_some_and(|o| o.setup != *setup) || face_changed;
        if !menu.is_open() || rebuild {
            if let Some(o) = self.open.take() {
                panels.destroy(o.title);
                for id in o.items {
                    panels.destroy(id);
                }
            }
        }
        if !menu.is_open() {
            return;
        }
        let selected = menu.selected;
        match &mut self.open {
            None => {
                let f = heading_forward(heading_of(head.orientation));
                let centre = head.position + f * DISTANCE;
                let place = |c: Vec3, size: Vec2| PanelPlacement::world_facing(c, Vec3::new(head.position.x, c.y, head.position.z), size).overlay();
                let title_at = centre + Vec3::Y * TITLE_UP;
                let title = panels.create(title_picture_in(lettering, &setup.title, &setup.hint), place(title_at, TITLE_SIZE));
                let items = setup
                    .entries
                    .iter()
                    .enumerate()
                    .map(|(k, e)| {
                        let c = centre + Vec3::Y * (FIRST_ITEM_UP - ITEM_STEP * k as f32);
                        panels.create(item_picture_in(lettering, &e.label, Some(k) == selected), place(c, ITEM_SIZE))
                    })
                    .collect();
                self.open = Some(OpenPanels { title, items, setup: setup.clone(), selected, floor: panels.floor() });
            }
            Some(o) if o.selected != selected => {
                for (k, (id, e)) in o.items.iter().zip(&setup.entries).enumerate() {
                    if Some(k) == selected || Some(k) == o.selected {
                        panels.update(*id, item_picture_in(lettering, &e.label, Some(k) == selected), None);
                    }
                }
                o.selected = selected;
            }
            Some(_) => {}
        }
        if let Some(o) = &mut self.open
            && o.floor != panels.floor()
        {
            let dy = panels.floor() - o.floor;
            for id in std::iter::once(o.title).chain(o.items.iter().copied()) {
                panels.lift(id, dy);
            }
            o.floor = panels.floor();
        }
    }

    /// The entry (id) a ray from `origin` along `dir` (world, unit) points at, while the
    /// menu is shown. (`panels` resolved for this frame.) Only the entries count: another
    /// panel between the controller and the menu (the head-locked central plate, while it
    /// still shows a message) does not block the pointing (so a plate in front of an entry
    /// never hides it from the ray).
    pub fn item_at(&self, panels: &Panels, origin: Vec3, dir: Vec3) -> Option<i32> {
        let o = self.open.as_ref()?;
        let hit = panels.hit_among(origin, dir, &|id| o.items.contains(&id))?;
        o.items.iter().position(|id| *id == hit.panel).and_then(|k| o.setup.entries.get(k)).map(|e| e.id)
    }

    /// The entries' panels while shown, top to bottom.
    pub fn item_panels(&self) -> Option<&[PanelId]> {
        self.open.as_ref().map(|o| o.items.as_slice())
    }

    /// The ring's panel, once made.
    pub fn ring_panel(&self) -> Option<PanelId> {
        self.ring
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use codebrix_hmd_core::glam::Quat;

    fn game_setup() -> MenuSetup {
        let mut s = MenuSetup::default();
        s.entries.push(MenuEntry::new(0, "RESTART"));
        s.entries.push(MenuEntry::new(1, "QUIT"));
        s.title = "GAME MENU".into();
        s
    }

    fn input() -> MenuInput {
        MenuInput::default()
    }

    #[test]
    fn the_menu_opens_on_a_completed_hold_and_closes_on_resume_a_tap_or_another_hold() {
        let s = game_setup();
        let mut m = Menu::default();
        assert!(m.step(&s, &input()).is_empty(), "nothing without a hold");
        assert_eq!(m.step(&s, &MenuInput { hold_completed: true, ..input() }), vec![MenuOutcome::Opened]);
        assert_eq!(m.highlighted(&s), Some(RESUME));
        for _ in 0..10 {
            assert!(m.step(&s, &input()).is_empty());
        }
        // Trigger on RESUME chooses it and closes.
        assert_eq!(m.step(&s, &MenuInput { trigger: 1.0, ..input() }), vec![MenuOutcome::Chosen(RESUME), MenuOutcome::Closed]);
        assert!(!m.is_open());
        // A second hold, or a tap, closes an open menu.
        m.step(&s, &MenuInput { hold_completed: true, ..input() });
        assert_eq!(m.step(&s, &MenuInput { hold_completed: true, ..input() }), vec![MenuOutcome::Closed]);
        m.step(&s, &MenuInput { hold_completed: true, ..input() });
        assert_eq!(m.step(&s, &MenuInput { tap: true, ..input() }), vec![MenuOutcome::Closed]);
        // Disabled: a hold does nothing, and an open menu closes.
        let off = MenuSetup { enabled: false, ..s.clone() };
        assert!(m.step(&off, &MenuInput { hold_completed: true, ..input() }).is_empty());
        m.step(&s, &MenuInput { hold_completed: true, ..input() });
        assert_eq!(m.step(&off, &input()), vec![MenuOutcome::Closed]);
    }

    #[test]
    fn a_trigger_held_when_the_menu_opens_does_not_choose() {
        let s = game_setup();
        let mut m = Menu::default();
        m.step(&s, &MenuInput { hold_completed: true, trigger: 1.0, ..input() });
        assert!(m.step(&s, &MenuInput { trigger: 1.0, ..input() }).is_empty());
        assert!(m.is_open(), "the held trigger must be released first");
        m.step(&s, &input());
        assert_eq!(m.step(&s, &MenuInput { trigger: 0.8, ..input() })[0], MenuOutcome::Chosen(RESUME));
    }

    #[test]
    fn the_stick_or_pointing_selects_and_the_trigger_chooses() {
        let s = game_setup();
        let mut m = Menu::default();
        m.step(&s, &MenuInput { hold_completed: true, ..input() });
        let down = MenuInput { stick: -1.0, ..input() };
        assert_eq!(m.step(&s, &down), vec![MenuOutcome::Moved(REALIGN)]);
        assert!(m.step(&s, &down).is_empty(), "one step per push");
        m.step(&s, &input());
        m.step(&s, &down);
        m.step(&s, &input());
        assert_eq!(m.step(&s, &down), vec![MenuOutcome::Moved(0)]);
        m.step(&s, &input());
        m.step(&s, &down);
        m.step(&s, &input());
        assert!(m.step(&s, &down).is_empty(), "the last entry is the end");
        assert_eq!(m.highlighted(&s), Some(1));
        let up = MenuInput { stick: 1.0, ..input() };
        m.step(&s, &input());
        assert_eq!(m.step(&s, &up), vec![MenuOutcome::Moved(0)]);
        assert_eq!(m.step(&s, &MenuInput { trigger: 1.0, ..input() }), vec![MenuOutcome::Chosen(0), MenuOutcome::Closed]);
        // Pointing at RECENTRE moves there; resting on it does not fight the stick.
        m.step(&s, &MenuInput { hold_completed: true, ..input() });
        let point = MenuInput { pointed: Some(RECENTRE), ..input() };
        assert_eq!(m.step(&s, &point), vec![MenuOutcome::Moved(RECENTRE)]);
        assert!(m.step(&s, &point).is_empty());
        assert_eq!(m.step(&s, &MenuInput { stick: 1.0, ..point }), vec![MenuOutcome::Moved(REALIGN)]);
        assert_eq!(m.step(&s, &MenuInput { trigger: 1.0, ..point })[0], MenuOutcome::Chosen(REALIGN));
    }

    #[test]
    fn pictures_show_the_highlight_and_the_ring_fills_from_the_right() {
        let r = ring_picture(0.5);
        assert_eq!(r.get(128 + 100, 128 - 3)[..3], YELLOW[..3], "the right side is filled at half");
        assert_eq!(r.get(128 - 100, 128 - 3)[..3], [90, 90, 100], "the left side is not");
        let m = item_picture("RESTART", true);
        assert!(m.pixels.chunks(4).any(|c| c == BLACK));
        assert!(title_picture("GAME MENU", "STICK OR POINT,\nTRIGGER: CHOOSE").pixels.chunks(4).any(|c| c == GREEN));
    }

    /// A menu open while the application changes the play space's altitude moves with it:
    /// its entries are pointed at from the raised head as from the ground.
    #[test]
    fn an_open_menu_rises_and_sinks_with_the_play_space() {
        let s = game_setup();
        let mut m = Menu::default();
        let mut panels = Panels::new();
        let mut mp = MenuPanels::default();
        let ground = Pose::new(Quat::IDENTITY, Vec3::new(0.0, 1.6, 0.0));
        m.step(&s, &MenuInput { hold_completed: true, ..input() });
        mp.update(&mut panels, &m, &s, &ground, None);
        for floor in [7.5f32, 30.0, 0.0] {
            let head = Pose::new(Quat::IDENTITY, Vec3::new(0.0, 1.6 + floor, 0.0));
            panels.set_floor(floor);
            mp.update(&mut panels, &m, &s, &head, None);
            panels.resolve(&head, [None, None]);
            let dir = Vec3::new(0.0, -0.32, -2.0).normalize();
            assert_eq!(mp.item_at(&panels, head.position, dir), Some(RECENTRE), "at a floor of {floor} m");
        }
    }

    /// The menu's panels are laid out 2 m ahead and each entry can be pointed at
    /// comfortably.
    #[test]
    fn the_menu_makes_its_panels_and_its_entries_can_be_pointed_at() {
        let s = game_setup();
        let mut m = Menu::default();
        let mut panels = Panels::new();
        let mut mp = MenuPanels::default();
        let head = Pose::new(Quat::IDENTITY, Vec3::new(0.0, 1.6, 0.0));
        m.step(&s, &MenuInput { hold_completed: true, ..input() });
        mp.update(&mut panels, &m, &s, &head, None);
        panels.resolve(&head, [None, None]);
        assert_eq!(mp.item_panels().unwrap().len(), 5);
        for (id, dy) in [(RESUME, 0.52), (REALIGN, 0.10), (RECENTRE, -0.32), (0, -0.74), (1, -1.16)] {
            let dir = Vec3::new(0.0, dy, -2.0).normalize();
            assert_eq!(mp.item_at(&panels, head.position, dir), Some(id));
            // Comfortably selectable: 15 cm above or below the centre (about 4 degrees) and
            // 60 cm to the side still hit it.
            for (dx, ddy) in [(0.0, 0.15), (0.0, -0.15), (0.6, 0.0), (-0.6, 0.0)] {
                let dir = Vec3::new(dx, dy + ddy, -2.0).normalize();
                assert_eq!(mp.item_at(&panels, head.position, dir), Some(id), "{id} {dx} {ddy}");
            }
        }
        let dir = Vec3::new(0.0, 0.31, -2.0).normalize();
        assert_eq!(mp.item_at(&panels, head.position, dir), None, "the gap between RESUME and REALIGN");
        // From a hand below and to the right of the head.
        let hand = head.position + Vec3::new(0.2, -0.4, -0.3);
        for (id, dy) in [(REALIGN, 0.10), (1, -1.16)] {
            let dir = (head.position + Vec3::new(0.0, dy, -2.0) - hand).normalize();
            assert_eq!(mp.item_at(&panels, hand, dir), Some(id), "from the hand: {id}");
        }
        m.close();
        mp.update(&mut panels, &m, &s, &head, None);
        assert!(mp.item_panels().is_none());
        // The ring shows while held.
        mp.update(&mut panels, &m, &s, &head, Some(0.4));
        panels.resolve(&head, [None, None]);
        assert!(panels.shown().any(|v| Some(v.id) == mp.ring_panel()));
        mp.update(&mut panels, &m, &s, &head, None);
        panels.resolve(&head, [None, None]);
        assert!(!panels.shown().any(|v| Some(v.id) == mp.ring_panel()));
    }
}
