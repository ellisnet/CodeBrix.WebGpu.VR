//! Commands and the command queue: how an application's changes reach the frame loop.
//!
//! Every call that changes the scene, a resource or a setting becomes a [`Command`]. The
//! call validates what it can at once and copies its data ON THE CALLING THREAD; the
//! command is applied by the frame loop at the start of a frame's update, never while a
//! frame is being drawn.
//!
//! # Atomic batches
//!
//! [`CommandQueue::begin`] / [`CommandQueue::commit`] bracket a batch on the calling thread
//! (nesting counts; only the outermost commit publishes it). Outside a bracket each command
//! is a batch of its own. At the start of each frame the frame loop takes the COMMITTED
//! batches in order ([`CommandQueue::take_next`]): a batch is always applied whole,
//! within one frame; once applying has used the frame's budget ([`APPLY_BUDGET`]) the
//! remaining batches wait for the next frame. So everything a batch holds becomes visible
//! in the same frame. The budget is wall-clock time on a live session (1 ms; 50 ms while the
//! loading display is up, [`crate::loading::LOADING_APPLY_BUDGET`]); a headless step has none
//! and applies every batch committed before it (see `crate::app`). The first batch of a frame
//! is always taken, so one batch that alone overruns the budget delays that frame (on the
//! headset it may miss a refresh) but never waits for ever.
//!
//! # Bounds
//!
//! The committed batches hold at most the queue's capacity in command data
//! ([`DEFAULT_QUEUE_BYTES`] unless the session's options say otherwise). On a live session
//! a commit that would exceed it waits until the render thread has drained enough (never
//! when nothing is waiting: one batch larger than the whole capacity is let through, so
//! that it cannot wait forever). A headless session has no render thread to wait for: there
//! the commit fails instead ([`QueueError::QueueFull`]) and the caller steps the session first
//! (except a batch larger than the whole capacity, which could never fit: it is let through).

use std::collections::{HashMap, VecDeque};
use std::sync::{Condvar, Mutex};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use codebrix_hmd_runtime::codebrix_hmd_core::glam::{Vec2, Vec3};
use codebrix_hmd_runtime::{ActivationSettings, LocomotionSettings, MenuEntry, PanelPlacement, PixelRect, WalkArea};

use crate::handles::Handle;
use crate::options::RuntimeSettings;

/// The default capacity of the command queue: 64 MiB of command data.
pub const DEFAULT_QUEUE_BYTES: u64 = 64 << 20;
/// How long applying commands may take per frame before the remaining batches wait for the
/// next frame (a batch is never split).
pub const APPLY_BUDGET: Duration = Duration::from_millis(1);

/// Native thumbstick locomotion as the application configures it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LocomotionConfig {
    /// Whether the sticks move the player (off by default: an application opts in).
    pub enabled: bool,
    /// Draw the comfort vignette from the movement (full during a snap turn).
    pub vignette: bool,
    /// The hand whose stick moves where the head looks (0 left, 1 right).
    pub move_hand: usize,
    /// The hand whose stick snap-turns about the head.
    pub turn_hand: usize,
    /// Speeds, angles, dead zones.
    pub settings: LocomotionSettings,
}

impl Default for LocomotionConfig {
    /// Off; left stick moves, right stick turns, vignette on, the runtime's settings.
    fn default() -> Self {
        Self { enabled: false, vignette: true, move_hand: 0, turn_hand: 1, settings: LocomotionSettings::default() }
    }
}

/// One change, applied by the frame loop.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// The run-time-changeable settings.
    Settings(RuntimeSettings),
    /// Destroy an object (its handle is already invalid).
    Destroy(Handle),
    /// Room to world: turn and translation.
    PlaySpaceSet {
        /// Turn about +Y, radians.
        yaw: f32,
        /// The room origin in the world, metres.
        offset: Vec3,
    },
    /// Put the head (as of the frame this is applied in) at a world x/z and heading.
    PlaceHead {
        /// World x and z.
        at: Vec2,
        /// World heading, radians.
        heading: f32,
    },
    /// Recentre before the next frame.
    Recentre,
    /// The eye height the floor is calibrated to.
    EyeHeight(f32),
    /// The play space's altitude: its floor's height above the world floor, metres (ABI 1.8).
    Altitude(f32),
    /// Thumbstick locomotion.
    Locomotion(LocomotionConfig),
    /// Where the head may walk.
    WalkArea(WalkArea),
    /// Park every controller for a new activation (REALIGN).
    Realign,
    /// What the activation flow shows.
    Activation(ActivationSettings),
    /// The menu's entries, title and hint.
    Menu {
        /// Entries top to bottom.
        entries: Vec<MenuEntry>,
        /// Title.
        title: String,
        /// The line under the title.
        hint: String,
    },
    /// Whether a hold opens the menu.
    MenuEnabled(bool),
    /// Close the menu without a choice.
    MenuClose,
    /// A new panel (hidden until it has content).
    PanelCreate {
        /// Its handle.
        handle: Handle,
        /// Where it is.
        placement: PanelPlacement,
    },
    /// Move a panel.
    PanelPlace {
        /// The panel.
        handle: Handle,
        /// Where it goes.
        placement: PanelPlacement,
    },
    /// Show or hide a panel.
    PanelVisible {
        /// The panel.
        handle: Handle,
        /// Shown (once it has content).
        visible: bool,
    },
    /// A panel's picture: RGBA8 (sRGB, straight alpha, rows top first, tightly packed).
    PanelPixels {
        /// The panel.
        handle: Handle,
        /// The picture's size, pixels.
        width: u32,
        /// Height.
        height: u32,
        /// `Some`: only this rectangle, and `rgba` holds just it; `None`: the whole picture.
        dirty: Option<PixelRect>,
        /// The pixels.
        rgba: Vec<u8>,
    },
    /// A STEREO panel's pictures (form 1 of the stereo panels): a picture per eye of one size,
    /// RGBA8 (sRGB, straight alpha, rows top first, tightly packed). Each eye: `Some((dirty,
    /// rgba))` - with a rectangle, `rgba` holds just it - or `None`: that eye's picture stays (on a
    /// panel that was not stereo at this size it starts transparent).
    PanelPixelsStereo {
        /// The panel.
        handle: Handle,
        /// The pictures' size, pixels.
        width: u32,
        /// Height.
        height: u32,
        /// The left eye's change.
        left: Option<(Option<PixelRect>, Vec<u8>)>,
        /// The right eye's change.
        right: Option<(Option<PixelRect>, Vec<u8>)>,
    },
    /// A panel's picture made from text on the calling thread (a text panel), with its
    /// flashing rate (Hz; 0 steady).
    PanelText {
        /// The panel.
        handle: Handle,
        /// The picture (RGBA8, sRGB, straight alpha, rows top first).
        image: codebrix_hmd_runtime::RgbaImage,
        /// Flashes per second (on half of each period), 0 for steady text.
        flash_rate: f32,
    },
    /// A panel's picture: a texture of the scene (also an animated or a text texture; straight
    /// alpha), shown as it is now and as it changes.
    PanelTexture {
        /// The panel.
        handle: Handle,
        /// The texture.
        texture: Handle,
    },
    /// A panel's picture: a list of sprites drawn into a canvas of the list's size (redrawn when
    /// the list changes or an animated texture in it shows a new frame).
    PanelSprites {
        /// The panel.
        handle: Handle,
        /// The list.
        list: Box<SpriteSpec>,
    },
    /// A change of the 3D scene (textures, meshes, materials, models, instances, animation,
    /// lighting, sky, fog, fade, ground, quality, effects).
    Scene(Box<crate::scene::SceneCommand>),
    /// A change of a 2D drawing or of what a panel shows of drawings.
    Drawing(Box<crate::drawings::DrawingCommand>),
    /// The loading display: begin or end it ([`crate::loading`]).
    Loading(crate::loading::LoadingCommand),
    /// The font of the library's own text (plate, hints, menu, loading line; `None`: the built-in
    /// dot font): see [`crate::lettering`].
    InterfaceFont(Option<codebrix_hmd_runtime::LetteringRef>),
    /// End the session (the frame loop quits cleanly).
    Quit,
}

impl Command {
    /// The bytes this command counts against the queue's capacity (its data plus a fixed
    /// overhead).
    pub fn bytes(&self) -> u64 {
        64 + match self {
            Command::PanelPixels { rgba, .. } => rgba.len() as u64,
            Command::PanelPixelsStereo { left, right, .. } => [left, right].iter().filter_map(|e| e.as_ref()).map(|e| e.1.len() as u64).sum(),
            Command::PanelText { image, .. } => image.pixels.len() as u64,
            Command::PanelSprites { list, .. } => list.items.iter().map(|i| 160 + i.text.len() as u64).sum(),
            Command::Scene(c) => c.bytes(),
            Command::Drawing(c) => c.bytes(),
            Command::WalkArea(a) => (a.colliders.len() * 12 + a.grid.as_ref().map_or(0, |g| g.blocked.len())) as u64,
            Command::Menu { entries, title, hint } => (entries.iter().map(|e| e.label.len() + 8).sum::<usize>() + title.len() + hint.len()) as u64,
            Command::Loading(crate::loading::LoadingCommand::Begin(o)) => o.text.as_ref().map_or(0, |t| t.len() as u64),
            _ => 0,
        }
    }
}

/// One sprite of a panel's list (the C interface's `CbhmdSprite`; textures and fonts by
/// handle).
#[derive(Debug, Clone, PartialEq)]
pub struct SpriteItem {
    /// 0 textured, 1 animated, 2 fill rect, 3 rect outline, 4 line, 5 triangle, 6 quad, 7 fill
    /// circle, 8 circle outline, 9 text.
    pub kind: u32,
    /// The texture (kinds 0 and 1).
    pub texture: Option<Handle>,
    /// A rectangle: x, y, width, height (panel pixels).
    pub dest: [f32; 4],
    /// The texture's region: x, y, width, height (texels; a width or height of 0 or less: to the
    /// texture's edge).
    pub source: [f32; 4],
    /// Corners, line ends, a triangle, a quad, a circle's centre or a text's origin.
    pub points: [Vec2; 4],
    /// Straight RGBA, 0 to 1.
    pub color: [f32; 4],
    /// Lines and outlines.
    pub thickness: f32,
    /// Circles.
    pub segments: u32,
    /// The transform it was drawn under (Matrix3x2 order).
    pub transform: [f32; 6],
    /// Text: the font, its size and the text.
    pub font: Option<Handle>,
    /// Pixels per em.
    pub text_size: f32,
    /// The text.
    pub text: String,
}

/// A panel's sprite list.
#[derive(Debug, Clone, PartialEq)]
pub struct SpriteSpec {
    /// The canvas's size, pixels.
    pub width: u32,
    /// Height.
    pub height: u32,
    /// The blend (BlendPreset's number: 0 opaque, 1 alpha blend, 2 premultiplied alpha, 3
    /// additive, 4 multiply, 5 premultiplied additive, 6 premultiplied multiply).
    pub blend: u32,
    /// Nearest-texel filtering.
    pub nearest: bool,
    /// The sprites in drawing order.
    pub items: Vec<SpriteItem>,
}

/// A committed batch.
#[derive(Debug)]
pub struct Batch {
    /// Its commands in order.
    pub commands: Vec<Command>,
    bytes: u64,
}

#[derive(Debug, Default)]
struct Open {
    depth: u32,
    commands: Vec<Command>,
    bytes: u64,
}

#[derive(Debug, Default)]
struct State {
    open: HashMap<ThreadId, Open>,
    committed: VecDeque<Batch>,
    committed_bytes: u64,
    /// Commits that had to wait for room (statistics).
    waits: u64,
    closed: bool,
}

/// The commit could not be queued: the queue is full and nothing drains it (a headless
/// session: step it), or the session is closing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueueError {
    /// Full; nothing drains it while the caller waits.
    QueueFull,
    /// The session is closing or closed.
    Closed,
}

/// The command queue (see the [module documentation](self)).
#[derive(Debug)]
pub struct CommandQueue {
    state: Mutex<State>,
    drained: Condvar,
    capacity: u64,
    /// Whether a render thread drains the queue (live) or the caller's steps do (headless).
    drained_by_thread: bool,
}

impl CommandQueue {
    /// A queue of `capacity` bytes; `drained_by_thread`: a render thread drains it (commits
    /// may wait), else commits beyond the capacity fail.
    pub fn new(capacity: u64, drained_by_thread: bool) -> Self {
        Self { state: Mutex::new(State::default()), drained: Condvar::new(), capacity: capacity.max(1 << 20), drained_by_thread }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Opens (or nests) the calling thread's batch.
    pub fn begin(&self) {
        let mut s = self.lock();
        s.open.entry(std::thread::current().id()).or_default().depth += 1;
    }

    /// Closes one level of the calling thread's batch; the outermost publishes it. False
    /// when the thread has no open batch.
    pub fn commit(&self) -> Result<bool, QueueError> {
        let id = std::thread::current().id();
        let open = {
            let mut s = self.lock();
            let Some(open) = s.open.get_mut(&id) else { return Ok(false) };
            open.depth -= 1;
            if open.depth > 0 {
                return Ok(true);
            }
            s.open.remove(&id).expect("present")
        };
        if !open.commands.is_empty() {
            self.publish(Batch { commands: open.commands, bytes: open.bytes })?;
        }
        Ok(true)
    }

    /// Whether the calling thread has an open batch.
    pub fn in_batch(&self) -> bool {
        self.lock().open.contains_key(&std::thread::current().id())
    }

    /// Adds a command: to the calling thread's open batch, or as a batch of its own.
    pub fn push(&self, command: Command) -> Result<(), QueueError> {
        let bytes = command.bytes();
        {
            let mut s = self.lock();
            if s.closed {
                return Err(QueueError::Closed);
            }
            if let Some(open) = s.open.get_mut(&std::thread::current().id()) {
                open.bytes += bytes;
                open.commands.push(command);
                return Ok(());
            }
        }
        self.publish(Batch { commands: vec![command], bytes })
    }

    fn publish(&self, batch: Batch) -> Result<(), QueueError> {
        let mut s = self.lock();
        loop {
            if s.closed {
                return Err(QueueError::Closed);
            }
            if s.committed.is_empty() || s.committed_bytes + batch.bytes <= self.capacity {
                break;
            }
            // Headless: one batch larger than the whole capacity could never fit, and nothing
            // drains the queue while the caller waits; it is let through (the queue holds it
            // until the next step).
            if !self.drained_by_thread && batch.bytes > self.capacity {
                break;
            }
            if !self.drained_by_thread {
                return Err(QueueError::QueueFull);
            }
            s.waits += 1;
            s = self.drained.wait_timeout(s, Duration::from_millis(100)).unwrap_or_else(|e| e.into_inner()).0;
        }
        s.committed_bytes += batch.bytes;
        s.committed.push_back(batch);
        Ok(())
    }

    /// The committed batches for this frame, in order: whole batches until applying them is
    /// expected to have used `budget` (measured by the caller through `started`: the first
    /// batch is always taken). Call [`applied`](Self::applied) after applying each.
    pub fn take_next(&self, started: Instant, budget: Duration, first: bool) -> Option<Batch> {
        if !first && started.elapsed() >= budget {
            return None;
        }
        self.lock().committed.pop_front()
    }

    /// A batch taken by [`take_next`](Self::take_next) has been applied: its bytes are free.
    pub fn applied(&self, batch: &Batch) {
        let mut s = self.lock();
        s.committed_bytes = s.committed_bytes.saturating_sub(batch.bytes);
        drop(s);
        self.drained.notify_all();
    }

    /// Batches waiting and the bytes they hold.
    pub fn waiting(&self) -> (usize, u64) {
        let s = self.lock();
        (s.committed.len(), s.committed_bytes)
    }

    /// How many commits had to wait for room.
    pub fn waits(&self) -> u64 {
        self.lock().waits
    }

    /// No more commands (the session is closing); waiting commits give up.
    pub fn close(&self) {
        self.lock().closed = true;
        self.drained.notify_all();
    }

    /// Whether [`close`](Self::close) was called.
    pub fn is_closed(&self) -> bool {
        self.lock().closed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_batch_is_published_whole_by_its_outermost_commit() {
        let q = CommandQueue::new(DEFAULT_QUEUE_BYTES, false);
        q.push(Command::Recentre).unwrap();
        q.begin();
        q.push(Command::EyeHeight(1.5)).unwrap();
        q.begin();
        q.push(Command::Realign).unwrap();
        assert!(q.commit().unwrap());
        assert_eq!(q.waiting().0, 1, "only the lone command so far");
        q.push(Command::MenuClose).unwrap();
        assert!(q.commit().unwrap());
        assert!(!q.commit().unwrap(), "no batch open");
        let now = Instant::now();
        let a = q.take_next(now, APPLY_BUDGET, true).unwrap();
        assert_eq!(a.commands, vec![Command::Recentre]);
        q.applied(&a);
        let b = q.take_next(now, Duration::from_secs(1), false).unwrap();
        assert_eq!(b.commands, vec![Command::EyeHeight(1.5), Command::Realign, Command::MenuClose]);
        q.applied(&b);
        assert_eq!(q.waiting(), (0, 0));
    }

    #[test]
    fn batches_of_other_threads_do_not_mix() {
        let q = std::sync::Arc::new(CommandQueue::new(DEFAULT_QUEUE_BYTES, false));
        q.begin();
        q.push(Command::Recentre).unwrap();
        let other = std::sync::Arc::clone(&q);
        std::thread::spawn(move || other.push(Command::Realign).unwrap()).join().unwrap();
        assert_eq!(q.waiting().0, 1, "the other thread's command is a batch of its own");
        q.commit().unwrap();
        let first = q.take_next(Instant::now(), APPLY_BUDGET, true).unwrap();
        assert_eq!(first.commands, vec![Command::Realign]);
    }

    #[test]
    fn a_full_headless_queue_refuses_and_a_closed_one_too() {
        let q = CommandQueue::new(1 << 20, false);
        let big = |n: usize| Command::PanelPixels { handle: Handle(1), width: 1, height: 1, dirty: None, rgba: vec![0; n] };
        q.push(big(700_000)).unwrap();
        assert_eq!(q.push(big(700_000)), Err(QueueError::QueueFull));
        // A single batch larger than the capacity passes when nothing waits.
        let b = q.take_next(Instant::now(), APPLY_BUDGET, true).unwrap();
        q.applied(&b);
        q.push(big(3 << 20)).unwrap();
        q.close();
        assert_eq!(q.push(Command::Recentre), Err(QueueError::Closed));
    }
}
