//! Bitmap panels: the one generic primitive for anything an application shows as an image
//! in the world (text, scores, menus, indicators): an RGBA picture supplied as CPU pixels,
//! shown as a flat, alpha-blended rectangle placed in the world, in front of the head, or
//! on a controller.
//!
//! # Pixel convention
//!
//! [`RgbaImage`]: 8 bits per channel, R G B A in that order, **sRGB-encoded colour** (as
//! image files and screens use it), **straight (not premultiplied) alpha**, rows **top
//! first**, tightly packed (`4 * width` bytes per row). Pixel (0, 0) is the top-left corner
//! as seen from the front.
//!
//! # Placement
//!
//! A [`PanelPlacement`] gives an [`Anchor`] (the world, the head, a frame that follows the
//! gaze lazily, or a controller), a pose relative to it and the panel's size in metres. The panel's centre is at the pose's
//! position; its picture faces along the pose's +Z axis (towards a viewer looking along
//! -Z), its +X is the picture's right, +Y its up. A head-anchored panel at
//! `(0, -0.1, -1.8)` with no rotation hangs 1.8 m in front of the eyes, facing them.
//!
//! A panel is either part of the scene (nearer things hide it) or an overlay drawn over
//! the scene ([`PanelLayer`]); head-locked panels made with [`PanelPlacement::head`] are
//! overlays.
//!
//! # Use
//!
//! [`Panels`] holds the panels on the CPU: [`create`](Panels::create),
//! [`update`](Panels::update) (whole image, optionally with the dirty rectangle that
//! changed, so only that part is uploaded), [`place`](Panels::place),
//! [`set_visible`](Panels::set_visible), [`destroy`](Panels::destroy), and
//! [`hit`](Panels::hit): where a ray (a controller's pointing ray) meets a panel, in panel
//! pixels. Each frame [`resolve`](Panels::resolve) them for the head's and controllers'
//! world poses; a renderer ([`PanelRenderer`], or any other that keeps the same contract)
//! uploads what changed and draws them, after the opaque scene, back to front. Uploads
//! happen only when an image changed, never because a panel moved.
//!
//! A panel may instead show a GPU texture made elsewhere (a sprite canvas, an animated
//! texture, any texture of the application's scene): [`PanelRenderer::set_external`] binds its
//! view in place of the panel's own picture, and [`Panels::set_pixel_size`] gives its size in
//! pixels for [`Panels::hit`]. [`PanelRenderer::draw_multiview`] draws the panels into a pass
//! that draws both eyes at once (multiview).
//!
//! # Stereo panels
//!
//! A panel may show a DIFFERENT picture to each eye on the same rectangle, so that what it shows
//! seems to lie in front of or behind its surface: [`Panels::set_stereo`] gives it a left-eye and
//! a right-eye picture of one size ([`Panels::write_eye_pixels`] changes a part of either), and
//! [`PanelRenderer::set_external_stereo`] binds a two-layer texture made elsewhere (layer 0 the
//! left eye's picture, layer 1 the right eye's: a 2D drawing drawn once per eye). The pictures of
//! a stereo panel live in ONE two-layer texture. In a pass per eye ([`PanelRenderer::draw`]) the
//! eye's layer is bound - through the same pipelines as every other panel; in a pass drawing both
//! eyes at once ([`PanelRenderer::draw_multiview`]) stereo panels are drawn by pipelines of their
//! own (made at the first stereo panel shown) that sample the layer of the view being drawn. A
//! MONO panel pays nothing for any of this: its pipelines, bindings and uploads are what they
//! were. A consumer with only one view (an offscreen capture of one eye) gets that eye's picture
//! because the eye passes are what it captures; [`Panels::image`] is the left eye's picture.

use codebrix_hmd_core::glam::{Mat3, Quat, Vec2, Vec3};
use codebrix_hmd_core::{Hand, Pose};
use codebrix_hmd_display::wgpu;

use crate::app::{EyeView, Gpu};

/// An RGBA picture: sRGB colour, straight alpha, rows top first (see the
/// [module documentation](self)).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaImage {
    /// Width, pixels.
    pub width: u32,
    /// Height, pixels.
    pub height: u32,
    /// `4 * width * height` bytes.
    pub pixels: Vec<u8>,
}

impl RgbaImage {
    /// A picture of one colour.
    pub fn filled(width: u32, height: u32, rgba: [u8; 4]) -> Self {
        Self { width, height, pixels: rgba.repeat((width * height) as usize) }
    }

    /// The pixel at (`x`, `y`).
    pub fn get(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * self.width + x) * 4) as usize;
        [self.pixels[i], self.pixels[i + 1], self.pixels[i + 2], self.pixels[i + 3]]
    }
}

/// A rectangle of pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelRect {
    /// Left column.
    pub x: u32,
    /// Top row.
    pub y: u32,
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
}

impl PixelRect {
    /// The smallest rectangle holding both.
    pub fn union(self, other: PixelRect) -> PixelRect {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        let r = (self.x + self.width).max(other.x + other.width);
        let b = (self.y + self.height).max(other.y + other.height);
        PixelRect { x, y, width: r - x, height: b - y }
    }

    /// This rectangle cut to an image of `width` x `height`.
    pub fn clamp_to(self, width: u32, height: u32) -> PixelRect {
        let x = self.x.min(width);
        let y = self.y.min(height);
        PixelRect { x, y, width: self.width.min(width - x), height: self.height.min(height - y) }
    }
}

/// What a panel is attached to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Anchor {
    /// Fixed in the world.
    World,
    /// Moves with the head (head-locked).
    Head,
    /// Moves with a controller (hidden while that controller has no pose).
    Hand(Hand),
    /// Follows the gaze LAZILY (as the forest game's controls panel does): an upright frame at the head's horizontal position, at a smoothed
    /// height of the head above the play space's floor (it follows height changes with a rate of 2
    /// per second; a change of the floor's own height - [`Panels::set_floor`], the play space's
    /// altitude - carries it at once, so it never lags behind while the wearer rises), turned
    /// to a heading that stays put while the gaze is within `slack` radians of it and turns
    /// towards the gaze when it is further off: each frame by the excess over 30 % of
    /// `slack`, but at most `turn_rate` radians a second (so at a normal frame rate it
    /// comes to rest just inside `slack`). The panel's pose is relative to that frame (-Z ahead
    /// along the followed heading, +Y up); [`PanelPlacement::follow_gaze`] puts a panel at a
    /// distance in front of it, facing the head. The frame starts at the gaze when the
    /// panel is first shown and jumps there again after [`Panels::reset_follow`] (a
    /// teleport or recentre). It moves only in [`Panels::resolve_moving`] (frame time).
    FollowGaze {
        /// How far the gaze may turn away before the frame follows, radians.
        slack: f32,
        /// The fastest the frame turns, radians per second.
        turn_rate: f32,
    },
}

/// The forest game's controls panel follows the gaze once it is more than this far off,
/// radians (35 degrees).
pub const FOLLOW_SLACK: f32 = 35.0 * std::f32::consts::PI / 180.0;
/// The forest game's controls panel turns at most this fast, radians a second (1.5 times a
/// quarter turn).
pub const FOLLOW_TURN_RATE: f32 = std::f32::consts::FRAC_PI_2 * 1.5;

/// The lazily following frame of an [`Anchor::FollowGaze`] panel.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Follow {
    yaw: f32,
    height: f32,
    started: bool,
}

impl Follow {
    /// `floor`: the world height of the play space's floor; the smoothed height is kept above it.
    fn update(&mut self, head: &Pose, dt: f32, slack: f32, turn_rate: f32, floor: f32) {
        let gaze = crate::playspace::heading_of(head.orientation);
        let above = head.position.y - floor;
        if !self.started {
            *self = Follow { yaw: gaze, height: above, started: true };
            return;
        }
        let off = crate::playspace::wrap_angle(gaze - self.yaw);
        if off.abs() > slack {
            let step = (off.abs() - slack * 0.3).min(turn_rate * dt);
            self.yaw = crate::playspace::wrap_angle(self.yaw + step * off.signum());
        }
        self.height += (above - self.height) * (1.0 - (-dt * 2.0).exp());
    }

    fn frame(&self, head: &Pose, floor: f32) -> Pose {
        Pose::new(Quat::from_rotation_y(self.yaw), Vec3::new(head.position.x, floor + self.height, head.position.z))
    }
}

/// Whether a panel can be hidden by the scene.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PanelLayer {
    /// Part of the scene: nearer things hide it (a sign on a tree).
    #[default]
    Scene,
    /// Drawn over the scene, never hidden by it (text the player must read, menus).
    Overlay,
}

/// Where a panel is and how big.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanelPlacement {
    /// What it is attached to.
    pub anchor: Anchor,
    /// Its centre and orientation relative to the anchor (it faces along +Z).
    pub pose: Pose,
    /// Width and height, metres.
    pub size: Vec2,
    /// Whether the scene can hide it.
    pub layer: PanelLayer,
}

impl PanelPlacement {
    /// A world panel centred at `center`, facing towards `facing` (a world point, for
    /// example the viewer's head; only its horizontal direction is used, so the panel
    /// stays upright).
    pub fn world_facing(center: Vec3, facing: Vec3, size: Vec2) -> Self {
        let d = Vec3::new(facing.x - center.x, 0.0, facing.z - center.z);
        let yaw = if d.length() > 1e-4 { d.x.atan2(d.z) } else { 0.0 };
        Self { anchor: Anchor::World, pose: Pose::new(Quat::from_rotation_y(yaw), center), size, layer: PanelLayer::Scene }
    }

    /// A head-locked panel `distance` metres in front of the eyes, `down` metres below
    /// their level, drawn over the scene.
    pub fn head(distance: f32, down: f32, size: Vec2) -> Self {
        Self { anchor: Anchor::Head, pose: Pose::new(Quat::IDENTITY, Vec3::new(0.0, -down, -distance)), size, layer: PanelLayer::Overlay }
    }

    /// A panel that follows the gaze lazily ([`Anchor::FollowGaze`]): `distance` metres in
    /// front of the followed frame, `down` metres below its height, facing the head, drawn
    /// over the scene; it follows once the gaze is more than `slack` radians off, at most
    /// `turn_rate` radians a second ([`FOLLOW_SLACK`] and [`FOLLOW_TURN_RATE`] are the
    /// forest game's).
    pub fn follow_gaze(distance: f32, down: f32, size: Vec2, slack: f32, turn_rate: f32) -> Self {
        Self { anchor: Anchor::FollowGaze { slack, turn_rate }, pose: Pose::new(Quat::IDENTITY, Vec3::new(0.0, -down, -distance)), size, layer: PanelLayer::Overlay }
    }

    /// The same placement drawn over the scene.
    pub fn overlay(mut self) -> Self {
        self.layer = PanelLayer::Overlay;
        self
    }
}

/// A panel's handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PanelId(pub u32);

/// Where a ray met a panel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanelHit {
    /// The panel.
    pub panel: PanelId,
    /// The point on it, in its pixels: x right, y down from the top-left corner.
    pub pixel: Vec2,
    /// Distance along the ray, metres.
    pub distance: f32,
}

#[derive(Debug, Clone, PartialEq)]
struct Entry {
    image: RgbaImage,
    /// The right eye's picture of a STEREO panel (the same size as `image`, which is then the left
    /// eye's); None for a mono panel.
    right: Option<RgbaImage>,
    /// Pixels of the right eye's picture changed since the last upload.
    right_dirty: Option<PixelRect>,
    placement: PanelPlacement,
    visible: bool,
    /// Pixels changed since the last upload (`None`: nothing to upload).
    dirty: Option<PixelRect>,
    /// Bumped when the image's size changes (the texture must be made again).
    generation: u32,
    /// World pose after [`Panels::resolve`] (`None`: not shown this frame).
    world: Option<Pose>,
    /// The followed frame of an [`Anchor::FollowGaze`] panel.
    follow: Follow,
    /// Its size in pixels when its picture is a texture made elsewhere (for hits).
    pixel_size: Option<(u32, u32)>,
}

/// The panels of an application, on the CPU; see the [module documentation](self).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Panels {
    entries: Vec<Option<Entry>>,
    /// The world height of the play space's floor (its altitude; [`Panels::set_floor`]).
    floor: f32,
}

/// A panel as a renderer needs it.
#[derive(Debug, Clone, Copy)]
pub struct PanelView<'a> {
    /// Its handle.
    pub id: PanelId,
    /// Its image.
    pub image: &'a RgbaImage,
    /// Its world pose this frame.
    pub world: Pose,
    /// Its size, metres.
    pub size: Vec2,
    /// Changed pixels to upload.
    pub dirty: Option<PixelRect>,
    /// Image-size generation.
    pub generation: u32,
    /// Whether the scene can hide it.
    pub layer: PanelLayer,
    /// Its picture's size in pixels (its image's, or the size given for a texture made
    /// elsewhere).
    pub pixel_size: (u32, u32),
    /// It shows a picture per eye ([`Panels::set_stereo`]).
    pub stereo: bool,
}

impl Panels {
    /// No panels.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a panel showing `image` at `placement` (visible).
    pub fn create(&mut self, image: RgbaImage, placement: PanelPlacement) -> PanelId {
        let full = PixelRect { x: 0, y: 0, width: image.width, height: image.height };
        let entry = Entry { image, right: None, right_dirty: None, placement, visible: true, dirty: Some(full), generation: 0, world: None, follow: Follow::default(), pixel_size: None };
        if let Some(i) = self.entries.iter().position(Option::is_none) {
            self.entries[i] = Some(entry);
            PanelId(i as u32)
        } else {
            self.entries.push(Some(entry));
            PanelId(self.entries.len() as u32 - 1)
        }
    }

    fn entry(&mut self, id: PanelId) -> Option<&mut Entry> {
        self.entries.get_mut(id.0 as usize).and_then(Option::as_mut)
    }

    /// Replaces a panel's image; `dirty` names the part that changed (`None`: all of it). A
    /// stereo panel becomes mono (both eyes see `image`).
    pub fn update(&mut self, id: PanelId, image: RgbaImage, dirty: Option<PixelRect>) {
        if let Some(e) = self.entry(id) {
            let was_stereo = e.right.take().is_some();
            e.right_dirty = None;
            let resized = was_stereo || (e.image.width, e.image.height) != (image.width, image.height);
            let full = PixelRect { x: 0, y: 0, width: image.width, height: image.height };
            let rect = if resized { full } else { dirty.unwrap_or(full).clamp_to(image.width, image.height) };
            e.dirty = Some(match (e.dirty, resized) {
                (Some(d), false) => d.union(rect),
                _ => rect,
            });
            if resized {
                e.generation += 1;
            }
            e.image = image;
        }
    }

    /// Makes a panel STEREO (see the [module documentation](self)): `left` for the left eye,
    /// `right` for the right eye, both of one size (false, and nothing changed, otherwise); the
    /// whole of both is uploaded. [`Panels::update`] makes it mono again.
    pub fn set_stereo(&mut self, id: PanelId, left: RgbaImage, right: RgbaImage) -> bool {
        if (left.width, left.height) != (right.width, right.height) || left.pixels.len() != right.pixels.len() {
            return false;
        }
        let Some(e) = self.entry(id) else { return false };
        let full = PixelRect { x: 0, y: 0, width: left.width, height: left.height };
        // A new size, or a mono panel becoming stereo: a new (two-layer) texture.
        if e.right.is_none() || (e.image.width, e.image.height) != (left.width, left.height) {
            e.generation += 1;
        }
        e.image = left;
        e.right = Some(right);
        e.dirty = Some(full);
        e.right_dirty = Some(full);
        true
    }

    /// Whether a panel shows a picture per eye.
    pub fn is_stereo(&self, id: PanelId) -> bool {
        self.entries.get(id.0 as usize).and_then(Option::as_ref).is_some_and(|e| e.right.is_some())
    }

    /// A stereo panel's right-eye picture (None for a mono panel).
    pub fn right_image(&self, id: PanelId) -> Option<&RgbaImage> {
        self.entries.get(id.0 as usize)?.as_ref()?.right.as_ref()
    }

    /// Moves a panel.
    pub fn place(&mut self, id: PanelId, placement: PanelPlacement) {
        if let Some(e) = self.entry(id) {
            e.placement = placement;
        }
    }

    /// Moves a panel straight up by `dy` metres (down when negative), relative to its anchor.
    pub fn lift(&mut self, id: PanelId, dy: f32) {
        if let Some(e) = self.entry(id) {
            e.placement.pose.position.y += dy;
        }
    }

    /// The world height of the play space's floor - its altitude above the world floor (0: on
    /// the ground). Set it every frame before resolving: the panels that follow the gaze keep
    /// their smoothed height ABOVE it, so they rise and sink with the play space at once
    /// instead of trailing behind (world and head panels are not affected).
    pub fn set_floor(&mut self, floor: f32) {
        self.floor = floor;
    }

    /// The floor height last given to [`set_floor`](Self::set_floor).
    pub fn floor(&self) -> f32 {
        self.floor
    }

    /// Shows or hides a panel.
    pub fn set_visible(&mut self, id: PanelId, visible: bool) {
        if let Some(e) = self.entry(id) {
            e.visible = visible;
        }
    }

    /// The size in pixels [`hit`](Self::hit) reports positions in, for a panel whose picture is
    /// a texture made elsewhere ([`PanelRenderer::set_external`]); `None`: its own image's size.
    pub fn set_pixel_size(&mut self, id: PanelId, size: Option<(u32, u32)>) {
        if let Some(e) = self.entry(id) {
            e.pixel_size = size;
        }
    }

    /// Removes a panel.
    pub fn destroy(&mut self, id: PanelId) {
        if let Some(slot) = self.entries.get_mut(id.0 as usize) {
            *slot = None;
        }
    }

    /// Whether `id` is a live panel.
    pub fn exists(&self, id: PanelId) -> bool {
        self.entries.get(id.0 as usize).is_some_and(Option::is_some)
    }

    /// A panel's image.
    pub fn image(&self, id: PanelId) -> Option<&RgbaImage> {
        self.entries.get(id.0 as usize)?.as_ref().map(|e| &e.image)
    }

    /// Works out every panel's world pose for a head at `head` and controllers at `hands`
    /// (world poses; `None`: that controller has no pose, its panels are hidden). Panels
    /// that follow the gaze do not move (see [`resolve_moving`](Self::resolve_moving)).
    pub fn resolve(&mut self, head: &Pose, hands: [Option<Pose>; 2]) {
        self.resolve_moving(head, hands, 0.0);
    }

    /// As [`resolve`](Self::resolve), with `dt` seconds since the last frame for the panels
    /// that follow the gaze ([`Anchor::FollowGaze`]).
    pub fn resolve_moving(&mut self, head: &Pose, hands: [Option<Pose>; 2], dt: f32) {
        for e in self.entries.iter_mut().flatten() {
            let anchor = match e.placement.anchor {
                Anchor::World => Some(Pose::IDENTITY),
                Anchor::Head => Some(*head),
                Anchor::Hand(h) => hands[h.index()],
                Anchor::FollowGaze { slack, turn_rate } => {
                    if e.visible {
                        e.follow.update(head, dt, slack, turn_rate, self.floor);
                    }
                    Some(e.follow.frame(head, self.floor))
                }
            };
            e.world = anchor.filter(|_| e.visible).map(|a| a.mul_pose(&e.placement.pose));
        }
    }

    /// The panels that follow the gaze jump to the gaze at the next resolve instead of
    /// swinging round (after the player was moved: a teleport, a recentre).
    pub fn reset_follow(&mut self) {
        for e in self.entries.iter_mut().flatten() {
            e.follow.started = false;
        }
    }

    /// Writes `rgba` (RGBA8, sRGB, straight alpha, rows top first, `stride` bytes per row)
    /// into the rectangle `rect` of a panel's picture; only that part is uploaded. The
    /// rectangle must lie inside the picture and `rgba` must hold it; returns false (and
    /// changes nothing) otherwise.
    pub fn write_pixels(&mut self, id: PanelId, rect: PixelRect, rgba: &[u8], stride: usize) -> bool {
        let Some(e) = self.entry(id) else { return false };
        let (w, h) = (e.image.width, e.image.height);
        if rect.width == 0 || rect.height == 0 || rect.x.checked_add(rect.width).is_none_or(|r| r > w) || rect.y.checked_add(rect.height).is_none_or(|b| b > h) {
            return false;
        }
        let row = rect.width as usize * 4;
        if stride < row || rgba.len() < stride * (rect.height as usize - 1) + row {
            return false;
        }
        for y in 0..rect.height as usize {
            let to = ((rect.y as usize + y) * w as usize + rect.x as usize) * 4;
            e.image.pixels[to..to + row].copy_from_slice(&rgba[y * stride..y * stride + row]);
        }
        e.dirty = Some(e.dirty.map_or(rect, |d| d.union(rect)));
        true
    }

    /// [`write_pixels`](Self::write_pixels) into one eye's picture of a STEREO panel (`eye` 0 the
    /// left, 1 the right); only that part of that eye is uploaded. False (nothing changed) for a
    /// mono panel's right eye, as for a rectangle outside the picture.
    pub fn write_eye_pixels(&mut self, id: PanelId, eye: usize, rect: PixelRect, rgba: &[u8], stride: usize) -> bool {
        if eye == 0 {
            return self.write_pixels(id, rect, rgba, stride);
        }
        let Some(e) = self.entry(id) else { return false };
        let Some(right) = e.right.as_mut() else { return false };
        let (w, h) = (right.width, right.height);
        if eye != 1 || rect.width == 0 || rect.height == 0 || rect.x.checked_add(rect.width).is_none_or(|r| r > w) || rect.y.checked_add(rect.height).is_none_or(|b| b > h) {
            return false;
        }
        let row = rect.width as usize * 4;
        if stride < row || rgba.len() < stride * (rect.height as usize - 1) + row {
            return false;
        }
        for y in 0..rect.height as usize {
            let to = ((rect.y as usize + y) * w as usize + rect.x as usize) * 4;
            right.pixels[to..to + row].copy_from_slice(&rgba[y * stride..y * stride + row]);
        }
        e.right_dirty = Some(e.right_dirty.map_or(rect, |d| d.union(rect)));
        true
    }

    /// The panels shown this frame (after [`resolve`](Self::resolve)), with what to upload.
    pub fn shown(&self) -> impl Iterator<Item = PanelView<'_>> {
        self.entries.iter().enumerate().filter_map(|(i, e)| {
            let e = e.as_ref()?;
            Some(PanelView {
                id: PanelId(i as u32),
                image: &e.image,
                pixel_size: e.pixel_size.unwrap_or((e.image.width, e.image.height)),
                world: e.world?,
                size: e.placement.size,
                dirty: e.dirty,
                generation: e.generation,
                layer: e.placement.layer,
                stereo: e.right.is_some(),
            })
        })
    }

    /// Every live panel's id, image-size generation and pending upload (shown or not).
    pub fn pending_uploads(&self) -> Vec<(PanelId, u32, PixelRect)> {
        self.entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| e.as_ref().and_then(|e| e.dirty.map(|d| (PanelId(i as u32), e.generation, d))))
            .collect()
    }

    /// Every live panel's pending uploads per eye: (id, image-size generation, the left eye's
    /// (or a mono panel's) changed rectangle, the right eye's) - only panels with something to
    /// upload.
    pub fn pending_eye_uploads(&self) -> Vec<(PanelId, u32, Option<PixelRect>, Option<PixelRect>)> {
        self.entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| e.as_ref().filter(|e| e.dirty.is_some() || e.right_dirty.is_some()).map(|e| (PanelId(i as u32), e.generation, e.dirty, e.right_dirty)))
            .collect()
    }

    /// Marks every pending upload as done (a renderer calls it after uploading).
    pub fn mark_uploaded(&mut self) {
        for e in self.entries.iter_mut().flatten() {
            e.dirty = None;
            e.right_dirty = None;
        }
    }

    /// The nearest shown panel a ray from `origin` along `dir` (unit) meets from its front
    /// or back, with the point in its pixels.
    pub fn hit(&self, origin: Vec3, dir: Vec3) -> Option<PanelHit> {
        self.hit_among(origin, dir, &|_| true)
    }

    /// As [`hit`](Self::hit), among the panels `wanted` accepts only (the others neither
    /// count nor block).
    pub fn hit_among(&self, origin: Vec3, dir: Vec3, wanted: &dyn Fn(PanelId) -> bool) -> Option<PanelHit> {
        let mut best: Option<PanelHit> = None;
        for view in self.shown().filter(|v| wanted(v.id)) {
            let normal = view.world.orientation * Vec3::Z;
            let denom = dir.dot(normal);
            if denom.abs() < 1e-5 {
                continue;
            }
            let t = (view.world.position - origin).dot(normal) / denom;
            if t <= 0.0 || best.is_some_and(|b| b.distance <= t) {
                continue;
            }
            let local = view.world.orientation.inverse() * (origin + dir * t - view.world.position);
            let (u, v) = (local.x / view.size.x + 0.5, 0.5 - local.y / view.size.y);
            if (0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v) {
                let pixel = Vec2::new(u * view.pixel_size.0 as f32, v * view.pixel_size.1 as f32);
                best = Some(PanelHit { panel: view.id, pixel, distance: t });
            }
        }
        best
    }
}

const PANEL_SHADER: &str = r#"
@group(0) @binding(0) var<uniform> view_proj: mat4x4<f32>;
@group(1) @binding(0) var picture: texture_2d<f32>;
@group(1) @binding(1) var picture_sampler: sampler;

struct Out {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_panel(@location(0) p: vec3<f32>, @location(1) uv: vec2<f32>) -> Out {
    var o: Out;
    o.pos = view_proj * vec4<f32>(p, 1.0);
    o.uv = uv;
    return o;
}

@fragment
fn fs_panel(i: Out) -> @location(0) vec4<f32> {
    // The texture is sRGB: sampling gives linear light; straight alpha is blended by the
    // pipeline's blend state.
    let c = textureSample(picture, picture_sampler, i.uv);
    if (c.a < 0.004) {
        discard;
    }
    return c;
}
"#;

/// The same for a pass that draws both eyes at once (multiview): each eye's view-projection is
/// taken by the view index.
const PANEL_SHADER_MULTIVIEW: &str = r#"
@group(0) @binding(0) var<uniform> view_proj: array<mat4x4<f32>, 2>;
@group(1) @binding(0) var picture: texture_2d<f32>;
@group(1) @binding(1) var picture_sampler: sampler;

struct Out {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_panel(@location(0) p: vec3<f32>, @location(1) uv: vec2<f32>, @builtin(view_index) view: u32) -> Out {
    var o: Out;
    o.pos = view_proj[view] * vec4<f32>(p, 1.0);
    o.uv = uv;
    return o;
}

@fragment
fn fs_panel(i: Out) -> @location(0) vec4<f32> {
    let c = textureSample(picture, picture_sampler, i.uv);
    if (c.a < 0.004) {
        discard;
    }
    return c;
}
"#;

/// The same for the STEREO panels of a pass that draws both eyes at once: the picture is the
/// panel's two-layer texture and each view samples its own layer (0 the left eye, 1 the right).
const PANEL_SHADER_MULTIVIEW_STEREO: &str = r#"
@group(0) @binding(0) var<uniform> view_proj: array<mat4x4<f32>, 2>;
@group(1) @binding(0) var picture: texture_2d_array<f32>;
@group(1) @binding(1) var picture_sampler: sampler;

struct Out {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) layer: u32,
};

@vertex
fn vs_panel(@location(0) p: vec3<f32>, @location(1) uv: vec2<f32>, @builtin(view_index) view: u32) -> Out {
    var o: Out;
    o.pos = view_proj[view] * vec4<f32>(p, 1.0);
    o.uv = uv;
    o.layer = view;
    return o;
}

@fragment
fn fs_panel(i: Out) -> @location(0) vec4<f32> {
    let c = textureSample(picture, picture_sampler, i.uv, i.layer);
    if (c.a < 0.004) {
        discard;
    }
    return c;
}
"#;

/// Which panel shader a set of pipelines is made for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PassKind {
    /// A pass per eye (every panel, mono or stereo: the eye's layer is bound).
    PerEye,
    /// A pass drawing both eyes at once, mono panels.
    Multiview,
    /// A pass drawing both eyes at once, stereo panels (two-layer pictures).
    MultiviewStereo,
}

/// The four pipelines of one kind of pass: (scene panels, overlay panels) x (straight alpha,
/// premultiplied alpha).
struct PanelPipelines {
    scene: wgpu::RenderPipeline,
    overlay: wgpu::RenderPipeline,
    scene_premultiplied: wgpu::RenderPipeline,
    overlay_premultiplied: wgpu::RenderPipeline,
}

impl PanelPipelines {
    fn get(&self, overlay: bool, premultiplied: bool) -> &wgpu::RenderPipeline {
        match (overlay, premultiplied) {
            (false, false) => &self.scene,
            (true, false) => &self.overlay,
            (false, true) => &self.scene_premultiplied,
            (true, true) => &self.overlay_premultiplied,
        }
    }
}

/// What a renderer needs to make panel pipelines later (the multiview ones, on first use).
struct PipelineRecipe {
    layout: wgpu::PipelineLayout,
    pair_layout: wgpu::PipelineLayout,
    /// The layout of the stereo panels' multiview pipelines (their picture is a two-layer array).
    stereo_layout: wgpu::PipelineLayout,
    depth: Option<wgpu::TextureFormat>,
    samples: u32,
    format: wgpu::TextureFormat,
}

fn panel_pipelines(device: &wgpu::Device, recipe: &PipelineRecipe, kind: PassKind) -> PanelPipelines {
    let multiview = kind != PassKind::PerEye;
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("codebrix-hmd-runtime panels"),
        source: wgpu::ShaderSource::Wgsl(
            match kind {
                PassKind::PerEye => PANEL_SHADER,
                PassKind::Multiview => PANEL_SHADER_MULTIVIEW,
                PassKind::MultiviewStereo => PANEL_SHADER_MULTIVIEW_STEREO,
            }
            .into(),
        ),
    });
    let attributes = [
        wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 0, shader_location: 0 },
        wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x2, offset: 12, shader_location: 1 },
    ];
    let make = |compare: wgpu::CompareFunction, blend: wgpu::BlendState| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("codebrix-hmd-runtime panels"),
            layout: Some(match kind {
                PassKind::PerEye => &recipe.layout,
                PassKind::Multiview => &recipe.pair_layout,
                PassKind::MultiviewStereo => &recipe.stereo_layout,
            }),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_panel"),
                compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout { array_stride: 20, step_mode: wgpu::VertexStepMode::Vertex, attributes: &attributes }],
            },
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, cull_mode: None, ..Default::default() },
            depth_stencil: recipe.depth.map(|format| wgpu::DepthStencilState { format, depth_write_enabled: Some(false), depth_compare: Some(compare), stencil: Default::default(), bias: Default::default() }),
            multisample: wgpu::MultisampleState { count: recipe.samples.max(1), ..Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_panel"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: recipe.format, blend: Some(blend), write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: if multiview { std::num::NonZeroU32::new(0b11) } else { None },
            cache: None,
        })
    };
    PanelPipelines {
        scene: make(wgpu::CompareFunction::Less, wgpu::BlendState::ALPHA_BLENDING),
        overlay: make(wgpu::CompareFunction::Always, wgpu::BlendState::ALPHA_BLENDING),
        scene_premultiplied: make(wgpu::CompareFunction::Less, wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
        overlay_premultiplied: make(wgpu::CompareFunction::Always, wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
    }
}

struct GpuPanel {
    texture: wgpu::Texture,
    /// The (left eye's) picture: layer 0.
    bind_group: wgpu::BindGroup,
    /// A stereo panel's own two pictures (None for a mono panel): see [`StereoGroups`].
    stereo: Option<StereoGroups>,
    vertices: wgpu::Buffer,
    generation: u32,
    size: (u32, u32),
}

/// The extra bindings of a stereo picture (a two-layer texture): its right eye's layer for a pass
/// per eye, and both layers as an array for a pass that draws both eyes at once.
struct StereoGroups {
    right: wgpu::BindGroup,
    array: wgpu::BindGroup,
}

/// A texture made elsewhere that a panel shows ([`PanelRenderer::set_external`],
/// [`PanelRenderer::set_external_stereo`]).
struct External {
    group: wgpu::BindGroup,
    premultiplied: bool,
    stereo: Option<StereoGroups>,
}

/// Draws [`Panels`] with wgpu: one texture per panel (uploaded only when its image
/// changed), alpha-blended quads drawn back to front, never writing depth: scene panels
/// are depth-tested against the scene, overlays are not (their depth test always passes)
/// and are drawn after the scene panels. A panel showing a texture made elsewhere
/// ([`set_external`](Self::set_external)) is drawn from that texture, with straight or
/// premultiplied alpha as it says.
pub struct PanelRenderer {
    pipelines: PanelPipelines,
    /// The pipelines of a pass drawing both eyes at once (made on first use).
    multiview: Option<PanelPipelines>,
    /// The pipelines of STEREO panels in a pass drawing both eyes at once (made at the first
    /// stereo panel shown while the multiview pipelines exist).
    multiview_stereo: Option<PanelPipelines>,
    /// The picture layout of stereo panels in that pass (a two-layer array and the sampler).
    stereo_picture_layout: wgpu::BindGroupLayout,
    /// Some stereo panel is shown this frame.
    stereo_shown: bool,
    /// The pipelines of one-sample passes, for a renderer made for multisampled passes (made on
    /// first use).
    one_sample: Option<PanelPipelines>,
    recipe: PipelineRecipe,
    picture_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniforms: [wgpu::Buffer; 2],
    view_groups: [wgpu::BindGroup; 2],
    /// Both eyes' view-projections in one buffer (`array<mat4x4<f32>, 2>`) and its group.
    pair_uniform: wgpu::Buffer,
    pair_group: wgpu::BindGroup,
    gpu_panels: Vec<Option<GpuPanel>>,
    /// Per panel index: the bindings of a texture made elsewhere and whether its alpha is
    /// premultiplied.
    external: std::collections::HashMap<usize, External>,
    order: Vec<usize>,
    overlay_order: Vec<usize>,
    /// Bytes uploaded by the last [`prepare`](Self::prepare).
    pub last_upload_bytes: usize,
}

impl PanelRenderer {
    /// A renderer for passes into eye textures of the GPU's format, with a depth attachment
    /// of `depth` (`None`: passes without depth; panels are then drawn over everything).
    pub fn new(gpu: &Gpu<'_>, depth: Option<wgpu::TextureFormat>) -> Self {
        Self::with_samples(gpu, depth, 1)
    }

    /// [`PanelRenderer::new`] for passes whose attachments have `samples` samples per pixel
    /// (1, or 4 for a multisampled scene pass the panels are drawn into).
    pub fn with_samples(gpu: &Gpu<'_>, depth: Option<wgpu::TextureFormat>, samples: u32) -> Self {
        let device = gpu.device;
        let view_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("codebrix-hmd-runtime panel view"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            }],
        });
        let picture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("codebrix-hmd-runtime panel picture"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("codebrix-hmd-runtime panels"),
            bind_group_layouts: &[Some(&view_layout), Some(&picture_layout)],
            immediate_size: 0,
        });
        // The multiview pipelines bind the same layouts (the pair buffer is one uniform too).
        let pair_layout = layout.clone();
        // Stereo panels in a multiview pass: their picture is a two-layer array.
        let stereo_picture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("codebrix-hmd-runtime stereo panel picture"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let stereo_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("codebrix-hmd-runtime stereo panels"),
            bind_group_layouts: &[Some(&view_layout), Some(&stereo_picture_layout)],
            immediate_size: 0,
        });
        let recipe = PipelineRecipe { layout, pair_layout, stereo_layout, depth, samples, format: gpu.eye_format };
        let pipelines = panel_pipelines(device, &recipe, PassKind::PerEye);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("codebrix-hmd-runtime panel sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let uniform = |size: u64| device.create_buffer(&wgpu::BufferDescriptor { label: Some("codebrix-hmd-runtime panel view"), size, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let group = |buffer: &wgpu::Buffer| device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("codebrix-hmd-runtime panel view"), layout: &view_layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() }] });
        let uniforms = [uniform(64), uniform(64)];
        let view_groups = [group(&uniforms[0]), group(&uniforms[1])];
        let pair_uniform = uniform(128);
        let pair_group = group(&pair_uniform);
        Self {
            pipelines,
            multiview: None,
            multiview_stereo: None,
            stereo_picture_layout,
            stereo_shown: false,
            one_sample: None,
            recipe,
            picture_layout,
            sampler,
            uniforms,
            view_groups,
            pair_uniform,
            pair_group,
            gpu_panels: Vec::new(),
            external: std::collections::HashMap::new(),
            order: Vec::new(),
            overlay_order: Vec::new(),
            last_upload_bytes: 0,
        }
    }

    /// Shows a texture made elsewhere on panel `id` instead of its own picture (`None`: its own
    /// picture again): `view` is a 2D view of a filterable colour texture (an sRGB texture gives
    /// linear light when sampled, as the panels' own pictures do), `premultiplied` whether its
    /// colours are already multiplied by its alpha. Kept until changed or the panel is
    /// destroyed; the texture's later contents show as they come.
    pub fn set_external(&mut self, gpu: &Gpu<'_>, id: PanelId, view: Option<(&wgpu::TextureView, bool)>) {
        match view {
            Some((view, premultiplied)) => {
                let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("codebrix-hmd-runtime panel picture (external)"),
                    layout: &self.picture_layout,
                    entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(view) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) }],
                });
                self.external.insert(id.0 as usize, External { group, premultiplied, stereo: None });
            }
            None => {
                self.external.remove(&(id.0 as usize));
            }
        }
    }

    /// [`set_external`](Self::set_external) for a STEREO panel: `texture` is a two-layer 2D array
    /// texture (layer 0 the left eye's picture, layer 1 the right eye's) of a filterable colour
    /// format; each eye is shown its layer. `None`: the panel's own picture again.
    pub fn set_external_stereo(&mut self, gpu: &Gpu<'_>, id: PanelId, texture: Option<(&wgpu::Texture, bool)>) {
        match texture {
            Some((texture, premultiplied)) => {
                let (left, stereo) = self.stereo_groups(gpu, texture, "codebrix-hmd-runtime stereo panel picture (external)");
                self.external.insert(id.0 as usize, External { group: left, premultiplied, stereo: Some(stereo) });
            }
            None => {
                self.external.remove(&(id.0 as usize));
            }
        }
    }

    /// The bindings of a two-layer picture: the left eye's layer (a 2D view, the panels' usual
    /// layout), and the right eye's layer and both as an array.
    fn stereo_groups(&self, gpu: &Gpu<'_>, texture: &wgpu::Texture, label: &str) -> (wgpu::BindGroup, StereoGroups) {
        let layer = |l: u32| texture.create_view(&wgpu::TextureViewDescriptor { label: Some(label), dimension: Some(wgpu::TextureViewDimension::D2), base_array_layer: l, array_layer_count: Some(1), ..Default::default() });
        let array = texture.create_view(&wgpu::TextureViewDescriptor { label: Some(label), dimension: Some(wgpu::TextureViewDimension::D2Array), base_array_layer: 0, array_layer_count: Some(2), ..Default::default() });
        let group = |layout: &wgpu::BindGroupLayout, view: &wgpu::TextureView| {
            gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout,
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(view) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) }],
            })
        };
        let left = group(&self.picture_layout, &layer(0));
        let right = group(&self.picture_layout, &layer(1));
        let array = group(&self.stereo_picture_layout, &array);
        (left, StereoGroups { right, array })
    }

    /// Uploads what changed in `panels` (textures, only for changed images), writes the
    /// shown panels' corners and the eye views, and sorts them back to front. Call once per
    /// frame after [`Panels::resolve`], before drawing.
    pub fn prepare(&mut self, gpu: &Gpu<'_>, panels: &mut Panels, views: &[EyeView; 2]) {
        self.last_upload_bytes = 0;
        let mut pair: Vec<u8> = Vec::with_capacity(128);
        for (i, view) in views.iter().enumerate() {
            let m = view.view_proj.to_cols_array();
            let bytes: Vec<u8> = m.iter().flat_map(|f| f.to_le_bytes()).collect();
            gpu.queue.write_buffer(&self.uniforms[i], 0, &bytes);
            pair.extend_from_slice(&bytes);
        }
        if self.multiview.is_some() {
            gpu.queue.write_buffer(&self.pair_uniform, 0, &pair);
        }
        // Textures (a stereo panel's two pictures are the two layers of one texture).
        for (id, generation, left_rect, right_rect) in panels.pending_eye_uploads() {
            let index = id.0 as usize;
            let Some(image) = panels.image(id) else { continue };
            let right = panels.right_image(id);
            let stereo = right.is_some();
            if self.gpu_panels.len() <= index {
                self.gpu_panels.resize_with(index + 1, || None);
            }
            let stale = self.gpu_panels[index].as_ref().is_none_or(|p| p.generation != generation || p.size != (image.width, image.height) || p.stereo.is_some() != stereo);
            let full = PixelRect { x: 0, y: 0, width: image.width, height: image.height };
            let (left_rect, right_rect) = if stale {
                self.gpu_panels[index] = Some(self.make_panel(gpu, image.width, image.height, generation, stereo));
                (Some(full), right.map(|_| full))
            } else {
                (left_rect, right_rect.filter(|_| stereo))
            };
            let panel = self.gpu_panels[index].as_ref().expect("made above");
            for (layer, picture, rect) in [(0u32, Some(image), left_rect), (1, right, right_rect)] {
                let (Some(picture), Some(rect)) = (picture, rect) else { continue };
                if rect.width == 0 || rect.height == 0 {
                    continue;
                }
                let offset = ((rect.y * picture.width + rect.x) * 4) as usize;
                gpu.queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &panel.texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d { x: rect.x, y: rect.y, z: layer },
                        aspect: wgpu::TextureAspect::All,
                    },
                    &picture.pixels[offset..],
                    wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(picture.width * 4), rows_per_image: Some(rect.height) },
                    wgpu::Extent3d { width: rect.width, height: rect.height, depth_or_array_layers: 1 },
                );
                self.last_upload_bytes += (rect.width * rect.height * 4) as usize;
            }
        }
        panels.mark_uploaded();
        // Drop textures of destroyed panels.
        for (i, slot) in self.gpu_panels.iter_mut().enumerate() {
            if slot.is_some() && !panels.exists(PanelId(i as u32)) {
                *slot = None;
            }
        }
        self.external.retain(|i, _| panels.exists(PanelId(*i as u32)));
        // Corners and order.
        let eye = (views[0].position + views[1].position) * 0.5;
        let mut shown: Vec<(usize, f32, PanelLayer)> = Vec::new();
        self.stereo_shown = false;
        for view in panels.shown() {
            let index = view.id.0 as usize;
            let Some(Some(panel)) = self.gpu_panels.get(index) else { continue };
            let r = Mat3::from_quat(view.world.orientation);
            let (hx, hy) = (r.x_axis * (view.size.x * 0.5), r.y_axis * (view.size.y * 0.5));
            let c = view.world.position;
            let corners = [(c - hx + hy, [0.0, 0.0]), (c - hx - hy, [0.0, 1.0]), (c + hx + hy, [1.0, 0.0]), (c + hx - hy, [1.0, 1.0])];
            let mut floats = Vec::with_capacity(20);
            for (p, uv) in corners {
                floats.extend_from_slice(&[p.x, p.y, p.z, uv[0], uv[1]]);
            }
            let bytes: Vec<u8> = floats.iter().flat_map(|f| f.to_le_bytes()).collect();
            gpu.queue.write_buffer(&panel.vertices, 0, &bytes);
            shown.push((index, c.distance(eye), view.layer));
            self.stereo_shown |= panel.stereo.is_some() || self.external.get(&index).is_some_and(|x| x.stereo.is_some());
        }
        // The stereo panels' pipelines of a pass drawing both eyes at once, at the first one shown.
        if self.stereo_shown && self.multiview.is_some() && self.multiview_stereo.is_none() {
            self.multiview_stereo = Some(panel_pipelines(gpu.device, &self.recipe, PassKind::MultiviewStereo));
        }
        shown.sort_by(|a, b| b.1.total_cmp(&a.1));
        self.order = shown.iter().filter(|s| s.2 == PanelLayer::Scene).map(|s| s.0).collect();
        self.overlay_order = shown.iter().filter(|s| s.2 == PanelLayer::Overlay).map(|s| s.0).collect();
    }

    fn make_panel(&self, gpu: &Gpu<'_>, width: u32, height: u32, generation: u32, stereo: bool) -> GpuPanel {
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("codebrix-hmd-runtime panel"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: if stereo { 2 } else { 1 } },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let (bind_group, stereo) = if stereo {
            let (left, groups) = self.stereo_groups(gpu, &texture, "codebrix-hmd-runtime stereo panel picture");
            (left, Some(groups))
        } else {
            let view = texture.create_view(&Default::default());
            let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("codebrix-hmd-runtime panel picture"),
                layout: &self.picture_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                ],
            });
            (group, None)
        };
        let vertices = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("codebrix-hmd-runtime panel corners"),
            size: 80,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        GpuPanel { texture, bind_group, stereo, vertices, generation, size: (width, height) }
    }

    /// Draws the shown panels into an eye's pass (`eye`: 0 left, 1 right): the scene's
    /// panels back to front, then the overlay's back to front.
    /// A stereo panel shows the eye's own picture.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, eye: usize) {
        self.record(pass, &self.pipelines, &self.view_groups[eye], Some(eye), None);
    }

    /// Makes the pipelines of [`draw_multiview`](Self::draw_multiview) (once; the device must
    /// have `wgpu::Features::MULTIVIEW`). Call before the frame's [`prepare`](Self::prepare).
    pub fn ensure_multiview(&mut self, gpu: &Gpu<'_>) {
        if self.multiview.is_none() {
            self.multiview = Some(panel_pipelines(gpu.device, &self.recipe, PassKind::Multiview));
        }
    }

    /// Draws the shown panels into a pass that draws BOTH eyes at once (`multiview_mask` 0b11,
    /// 2-layer attachments, layer 0 the left eye), in the same order as [`draw`](Self::draw).
    /// Needs [`ensure_multiview`](Self::ensure_multiview) before the frame's
    /// [`prepare`](Self::prepare); draws nothing otherwise.
    /// Stereo panels are drawn by their own pipelines, each view sampling its eye's picture.
    pub fn draw_multiview(&self, pass: &mut wgpu::RenderPass<'_>) {
        if let Some(pipelines) = &self.multiview {
            self.record(pass, pipelines, &self.pair_group, None, self.multiview_stereo.as_ref());
        }
    }

    /// Makes the pipelines of [`draw_one_sample`](Self::draw_one_sample) (once).
    pub fn ensure_one_sample(&mut self, gpu: &Gpu<'_>) {
        if self.one_sample.is_none() {
            let recipe = PipelineRecipe { samples: 1, layout: self.recipe.layout.clone(), pair_layout: self.recipe.pair_layout.clone(), stereo_layout: self.recipe.stereo_layout.clone(), depth: self.recipe.depth, format: self.recipe.format };
            self.one_sample = Some(panel_pipelines(gpu.device, &recipe, PassKind::PerEye));
        }
    }

    /// [`draw`](Self::draw) into a ONE-sample pass, for a renderer made for multisampled passes
    /// (panels drawn after a scene's own passes against its resolved depth). Needs
    /// [`ensure_one_sample`](Self::ensure_one_sample); draws nothing otherwise.
    pub fn draw_one_sample(&self, pass: &mut wgpu::RenderPass<'_>, eye: usize) {
        if let Some(pipelines) = &self.one_sample {
            self.record(pass, pipelines, &self.view_groups[eye], Some(eye), None);
        }
    }

    /// True when some panel is shown (in the scene or over it).
    pub fn has_shown(&self) -> bool {
        !self.order.is_empty() || !self.overlay_order.is_empty()
    }

    /// Records the shown panels: `eye` Some for a pass per eye (a stereo panel binds that eye's
    /// layer), None for a pass drawing both eyes at once (a stereo panel is drawn by `stereo`'s
    /// pipelines from its two-layer array; without them - never expected - its left picture).
    fn record(&self, pass: &mut wgpu::RenderPass<'_>, pipelines: &PanelPipelines, view_group: &wgpu::BindGroup, eye: Option<usize>, stereo: Option<&PanelPipelines>) {
        for (overlay, order) in [(false, &self.order), (true, &self.overlay_order)] {
            if order.is_empty() {
                continue;
            }
            pass.set_bind_group(0, view_group, &[]);
            // (premultiplied, drawn by the stereo pipelines)
            let mut bound: Option<(bool, bool)> = None;
            for &i in order {
                if let Some(Some(p)) = self.gpu_panels.get(i) {
                    let (left, premultiplied, groups) = match self.external.get(&i) {
                        Some(x) => (&x.group, x.premultiplied, x.stereo.as_ref()),
                        None => (&p.bind_group, false, p.stereo.as_ref()),
                    };
                    // The picture this pass shows of the panel.
                    let (group, by_stereo) = match (groups, eye, stereo) {
                        (None, _, _) => (left, false),
                        (Some(g), Some(1), _) => (&g.right, false),
                        (Some(_), Some(_), _) => (left, false),
                        (Some(g), None, Some(_)) => (&g.array, true),
                        (Some(_), None, None) => (left, false),
                    };
                    if bound != Some((premultiplied, by_stereo)) {
                        let set = if by_stereo { stereo.unwrap_or(pipelines) } else { pipelines };
                        pass.set_pipeline(set.get(overlay, premultiplied));
                        bound = Some((premultiplied, by_stereo));
                    }
                    pass.set_bind_group(1, group, &[]);
                    pass.set_vertex_buffer(0, p.vertices.slice(..));
                    pass.draw(0..4, 0..1);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ray_hits_a_panel_in_its_pixels() {
        let mut panels = Panels::new();
        let id = panels.create(RgbaImage::filled(200, 100, [255, 0, 0, 255]), PanelPlacement::head(2.0, 0.0, Vec2::new(2.0, 1.0)));
        let head = Pose::new(Quat::from_rotation_y(0.5), Vec3::new(1.0, 1.6, 0.0));
        panels.resolve(&head, [None, None]);
        // Straight ahead of the head: the centre.
        let dir = head.orientation * Vec3::NEG_Z;
        let hit = panels.hit(head.position, dir).unwrap();
        assert_eq!(hit.panel, id);
        assert!((hit.pixel - Vec2::new(100.0, 50.0)).length() < 0.01, "{:?}", hit.pixel);
        assert!((hit.distance - 2.0).abs() < 1e-4);
        // Up and to the left: the top-left quarter.
        let dir = head.orientation * Vec3::new(-0.4, 0.2, -2.0).normalize();
        let hit = panels.hit(head.position, dir).unwrap();
        assert!(hit.pixel.x < 100.0 && hit.pixel.y < 50.0, "{:?}", hit.pixel);
        // Missing it, and hidden panels are not hit.
        assert!(panels.hit(head.position, head.orientation * Vec3::new(0.0, 1.0, -0.5).normalize()).is_none());
        panels.set_visible(id, false);
        panels.resolve(&head, [None, None]);
        assert!(panels.hit(head.position, head.orientation * Vec3::NEG_Z).is_none());
    }

    #[test]
    fn uploads_are_only_for_changed_pixels_and_hand_panels_follow_the_hand() {
        let mut panels = Panels::new();
        let a = panels.create(RgbaImage::filled(64, 32, [0; 4]), PanelPlacement::head(1.5, 0.0, Vec2::new(0.4, 0.2)));
        assert_eq!(panels.pending_uploads(), vec![(a, 0, PixelRect { x: 0, y: 0, width: 64, height: 32 })]);
        panels.mark_uploaded();
        assert!(panels.pending_uploads().is_empty());
        // Moving needs no upload.
        panels.place(a, PanelPlacement::head(1.0, 0.1, Vec2::new(0.4, 0.2)));
        assert!(panels.pending_uploads().is_empty());
        // Two dirty rectangles add up.
        let img = RgbaImage::filled(64, 32, [9; 4]);
        panels.update(a, img.clone(), Some(PixelRect { x: 2, y: 3, width: 4, height: 5 }));
        panels.update(a, img, Some(PixelRect { x: 10, y: 1, width: 2, height: 2 }));
        assert_eq!(panels.pending_uploads(), vec![(a, 0, PixelRect { x: 2, y: 1, width: 10, height: 7 })]);
        // A new size means a new texture and a whole upload.
        panels.update(a, RgbaImage::filled(32, 32, [1; 4]), Some(PixelRect { x: 0, y: 0, width: 1, height: 1 }));
        assert_eq!(panels.pending_uploads(), vec![(a, 1, PixelRect { x: 0, y: 0, width: 32, height: 32 })]);
        let h = panels.create(
            RgbaImage::filled(8, 8, [0; 4]),
            PanelPlacement { anchor: Anchor::Hand(Hand::Left), pose: Pose::new(Quat::IDENTITY, Vec3::Y * 0.1), size: Vec2::splat(0.1), layer: PanelLayer::Scene },
        );
        panels.resolve(&Pose::IDENTITY, [None, None]);
        assert!(panels.shown().all(|v| v.id != h), "no controller: hidden");
        panels.resolve(&Pose::IDENTITY, [Some(Pose::new(Quat::IDENTITY, Vec3::new(0.3, 1.0, -0.4))), None]);
        let v = panels.shown().find(|v| v.id == h).unwrap();
        assert!((v.world.position - Vec3::new(0.3, 1.1, -0.4)).length() < 1e-6);
        panels.destroy(a);
        assert!(!panels.exists(a));
        // A freed slot is used again.
        let c = panels.create(RgbaImage::filled(1, 1, [0; 4]), PanelPlacement::head(1.0, 0.0, Vec2::ONE));
        assert_eq!(c, a);
    }

    /// A panel following the gaze stays put while the gaze moves a little, then turns
    /// towards it at most at its turn rate, and keeps facing the head.
    #[test]
    fn a_follow_gaze_panel_follows_lazily() {
        let mut panels = Panels::new();
        let id = panels.create(RgbaImage::filled(4, 4, [9; 4]), PanelPlacement::follow_gaze(2.2, 0.05, Vec2::splat(0.85), FOLLOW_SLACK, FOLLOW_TURN_RATE));
        let at = |panels: &Panels| panels.shown().find(|v| v.id == id).unwrap().world;
        let head = |yaw: f32| Pose::new(Quat::from_rotation_y(yaw), Vec3::new(0.0, 1.6, 0.0));
        panels.resolve_moving(&head(0.0), [None, None], 0.011);
        let start = at(&panels).position;
        assert!((start - Vec3::new(0.0, 1.55, -2.2)).length() < 1e-4, "{start}");
        // 20 degrees off: within the slack, nothing moves.
        for _ in 0..90 {
            panels.resolve_moving(&head(20f32.to_radians()), [None, None], 0.011);
        }
        assert!((at(&panels).position - start).length() < 1e-4);
        // 90 degrees off: it turns, not faster than its rate, and ends within the slack.
        panels.resolve_moving(&head(90f32.to_radians()), [None, None], 0.1);
        let p = at(&panels).position;
        let turned = (-p.x).atan2(-p.z);
        assert!(turned > 0.0 && turned <= FOLLOW_TURN_RATE * 0.1 + 1e-4, "{turned}");
        for _ in 0..200 {
            panels.resolve_moving(&head(90f32.to_radians()), [None, None], 0.011);
        }
        let p = at(&panels);
        let turned = (-p.position.x).atan2(-p.position.z);
        assert!((90f32.to_radians() - turned).abs() <= FOLLOW_SLACK + 1e-3, "{}", turned.to_degrees());
        let towards_head = (Vec3::new(0.0, p.position.y, 0.0) - p.position).normalize();
        assert!((p.orientation * Vec3::Z - towards_head).length() < 1e-4, "faces the head");
        // After a reset it jumps to the gaze.
        panels.reset_follow();
        panels.resolve_moving(&head(-1.0), [None, None], 0.011);
        let p = at(&panels).position;
        assert!(((-p.x).atan2(-p.z) + 1.0).abs() < 1e-4);
    }

    /// While the play space rises (its floor - the altitude - goes up), a panel following the
    /// gaze rises with it in the same frame (no lag behind the eyes); a crouch above that floor
    /// is still followed smoothly.
    #[test]
    fn a_follow_gaze_panel_rises_with_the_floor_at_once() {
        let mut panels = Panels::new();
        let id = panels.create(RgbaImage::filled(4, 4, [9; 4]), PanelPlacement::follow_gaze(2.0, 0.0, Vec2::splat(0.5), FOLLOW_SLACK, FOLLOW_TURN_RATE));
        let at = |panels: &Panels| panels.shown().find(|v| v.id == id).unwrap().world.position;
        let dt = 1.0 / 90.0;
        panels.resolve_moving(&Pose::new(Quat::IDENTITY, Vec3::new(0.0, 1.6, 0.0)), [None, None], dt);
        // Two seconds rising at 2 m/s: every frame the panel is at eye level.
        for k in 1..=180 {
            let floor = k as f32 * 2.0 * dt;
            panels.set_floor(floor);
            panels.resolve_moving(&Pose::new(Quat::IDENTITY, Vec3::new(0.0, floor + 1.6, 0.0)), [None, None], dt);
            assert!((at(&panels).y - (floor + 1.6)).abs() < 1e-4, "frame {k}: {} at a floor of {floor}", at(&panels).y);
        }
        assert_eq!(panels.floor(), 4.0);
        // A crouch of 0.5 m at that altitude: followed smoothly (not at once).
        panels.resolve_moving(&Pose::new(Quat::IDENTITY, Vec3::new(0.0, 4.0 + 1.1, 0.0)), [None, None], dt);
        let y = at(&panels).y;
        assert!(y < 5.6 - 1e-3 && y > 5.1 + 0.4, "{y}");
    }

    #[test]
    fn written_pixels_land_in_place_and_mark_only_their_rectangle() {
        let mut panels = Panels::new();
        let id = panels.create(RgbaImage::filled(8, 4, [0; 4]), PanelPlacement::head(1.0, 0.0, Vec2::ONE));
        panels.mark_uploaded();
        let rect = PixelRect { x: 2, y: 1, width: 3, height: 2 };
        // Rows of 3 pixels with 4 bytes of padding each.
        let mut rgba = Vec::new();
        for y in 0..2u8 {
            for x in 0..3u8 {
                rgba.extend_from_slice(&[x, y, 7, 255]);
            }
            rgba.extend_from_slice(&[0; 4]);
        }
        assert!(panels.write_pixels(id, rect, &rgba, 16));
        assert_eq!(panels.image(id).unwrap().get(4, 2), [2, 1, 7, 255]);
        assert_eq!(panels.image(id).unwrap().get(1, 1), [0; 4]);
        assert_eq!(panels.pending_uploads(), vec![(id, 0, rect)]);
        assert!(!panels.write_pixels(id, PixelRect { x: 6, y: 0, width: 3, height: 1 }, &rgba, 16), "outside the picture");
        assert!(!panels.write_pixels(id, rect, &rgba[..20], 16), "too few bytes");
    }

    #[test]
    fn world_panels_face_the_viewer() {
        let p = PanelPlacement::world_facing(Vec3::new(0.0, 1.5, -2.0), Vec3::new(0.0, 1.6, 0.0), Vec2::ONE);
        let normal = p.pose.orientation * Vec3::Z;
        assert!((normal - Vec3::Z).length() < 1e-5, "{normal}");
        let p = PanelPlacement::world_facing(Vec3::new(3.0, 1.5, 0.0), Vec3::ZERO, Vec2::ONE);
        assert!((p.pose.orientation * Vec3::Z - Vec3::NEG_X).length() < 1e-5);
    }
}
