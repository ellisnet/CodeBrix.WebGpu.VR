//! Handles: 64-bit names of the objects an application creates (panels, textures, meshes,
//! materials, mesh instances, models, model instances, levels of detail, grounds, fonts, effects,
//! water, 2D drawings and their fonts).
//!
//! Layout of a handle (the C interface's `CbhmdHandle`): bits 56-63 the object's KIND
//! ([`HandleKind`]), bits 32-55 a GENERATION, bits 0-31 a SLOT; 0 is "no object". A
//! creating call allocates the handle synchronously (so the application can use it in the
//! same batch) and the object comes into being when its command is applied. Destroying a
//! handle makes it invalid at once (every later use is an invalid-handle error); its slot
//! is reused, with the next generation, only after the destroy command has been applied, so
//! a stale handle never names a newer object.

use std::sync::Mutex;

/// What a handle names (its top byte).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum HandleKind {
    /// A panel.
    Panel = 1,
    /// A texture made from RGBA pixels (also a text texture).
    Texture = 2,
    /// A mesh (CPU geometry uploaded once).
    Mesh = 3,
    /// A lit material for meshes.
    Material = 4,
    /// A placed mesh with a material.
    MeshInstance = 5,
    /// A model from a CBMD blob.
    Model = 6,
    /// A placed model (its animation player included).
    ModelInstance = 7,
    /// A level-of-detail instance grouping model instances.
    Lod = 8,
    /// A ground (kept on the GPU, switched with `ground_use`).
    Ground = 9,
    /// A font: process-wide, not tied to a session ([`crate::fonts`]).
    Font = 10,
    /// An environment (a baked panorama or procedural sky: image-based light, skybox).
    Environment = 11,
    /// A glow layer.
    GlowLayer = 12,
    /// A GPU particle system.
    ParticleSystem = 13,
    /// A wave field (water simulated on the GPU).
    WaveField = 14,
    /// A water surface.
    WaterSurface = 15,
    /// A water mask (a coverage picture).
    WaterMask = 16,
    /// A 2D drawing (shown on panels; [`crate::drawings`]).
    Drawing = 17,
    /// A drawing font: process-wide, not tied to a session ([`crate::drawing_services`]).
    DrawingFont = 18,
}

impl HandleKind {
    fn from_byte(b: u8) -> Option<Self> {
        match b {
            1 => Some(HandleKind::Panel),
            2 => Some(HandleKind::Texture),
            3 => Some(HandleKind::Mesh),
            4 => Some(HandleKind::Material),
            5 => Some(HandleKind::MeshInstance),
            6 => Some(HandleKind::Model),
            7 => Some(HandleKind::ModelInstance),
            8 => Some(HandleKind::Lod),
            9 => Some(HandleKind::Ground),
            10 => Some(HandleKind::Font),
            11 => Some(HandleKind::Environment),
            12 => Some(HandleKind::GlowLayer),
            13 => Some(HandleKind::ParticleSystem),
            14 => Some(HandleKind::WaveField),
            15 => Some(HandleKind::WaterSurface),
            16 => Some(HandleKind::WaterMask),
            17 => Some(HandleKind::Drawing),
            18 => Some(HandleKind::DrawingFont),
            _ => None,
        }
    }
}

/// A handle (see the [module documentation](self)).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Handle(pub u64);

impl Handle {
    const GENERATION_MASK: u64 = 0x00ff_ffff;

    fn new(kind: HandleKind, generation: u32, slot: u32) -> Self {
        Handle((u64::from(kind as u8) << 56) | ((u64::from(generation) & Self::GENERATION_MASK) << 32) | u64::from(slot))
    }

    /// Its kind (`None`: 0 or not a known kind).
    pub fn kind(self) -> Option<HandleKind> {
        HandleKind::from_byte((self.0 >> 56) as u8)
    }

    /// Its slot.
    pub fn slot(self) -> u32 {
        self.0 as u32
    }

    /// Its generation.
    pub fn generation(self) -> u32 {
        ((self.0 >> 32) & Self::GENERATION_MASK) as u32
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SlotState {
    /// Free for a new handle.
    Free,
    /// Names a live object (or one whose create command waits).
    Live(HandleKind),
    /// Destroyed by the application; its destroy command has not been applied yet.
    Dying,
}

#[derive(Debug)]
struct Slot {
    generation: u32,
    state: SlotState,
}

/// The handles of one session; thread-safe (callers allocate, the render thread frees).
#[derive(Debug, Default)]
pub struct HandleTable {
    slots: Mutex<Vec<Slot>>,
}

impl HandleTable {
    /// A new handle of `kind`.
    pub fn allocate(&self, kind: HandleKind) -> Handle {
        let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = slots.iter().position(|s| s.state == SlotState::Free) {
            let s = &mut slots[i];
            s.generation = (s.generation + 1) & Handle::GENERATION_MASK as u32;
            // Generation 0 is never handed out, so that no live handle is a small number.
            if s.generation == 0 {
                s.generation = 1;
            }
            s.state = SlotState::Live(kind);
            return Handle::new(kind, s.generation, i as u32);
        }
        slots.push(Slot { generation: 1, state: SlotState::Live(kind) });
        Handle::new(kind, 1, slots.len() as u32 - 1)
    }

    /// Whether `h` names a live object of `kind` (`None`: of any kind).
    pub fn is_live(&self, h: Handle, kind: Option<HandleKind>) -> bool {
        let Some(k) = h.kind() else { return false };
        if kind.is_some_and(|want| want != k) {
            return false;
        }
        let slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        slots.get(h.slot() as usize).is_some_and(|s| s.generation == h.generation() && s.state == SlotState::Live(k))
    }

    /// Marks `h` destroyed (invalid from now on); false if it was not live.
    pub fn kill(&self, h: Handle) -> bool {
        let Some(k) = h.kind() else { return false };
        let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        match slots.get_mut(h.slot() as usize) {
            Some(s) if s.generation == h.generation() && s.state == SlotState::Live(k) => {
                s.state = SlotState::Dying;
                true
            }
            _ => false,
        }
    }

    /// The destroy command of `h` has been applied: its slot may be reused.
    pub fn release(&self, h: Handle) {
        let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = slots.get_mut(h.slot() as usize)
            && s.generation == h.generation()
            && s.state == SlotState::Dying
        {
            s.state = SlotState::Free;
        }
    }

    /// Live handles.
    pub fn live_count(&self) -> usize {
        self.slots.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|s| matches!(s.state, SlotState::Live(_))).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_destroyed_handle_stays_invalid_when_its_slot_is_reused() {
        let t = HandleTable::default();
        let a = t.allocate(HandleKind::Panel);
        assert_eq!(a.kind(), Some(HandleKind::Panel));
        assert!(a.0 >> 56 == 1 && a.generation() == 1 && a.slot() == 0);
        assert!(t.is_live(a, Some(HandleKind::Panel)));
        assert!(t.kill(a));
        assert!(!t.is_live(a, None), "invalid at once");
        assert!(!t.kill(a), "twice is an error");
        // Not reused before the destroy is applied.
        let b = t.allocate(HandleKind::Panel);
        assert_eq!(b.slot(), 1);
        t.release(a);
        let c = t.allocate(HandleKind::Panel);
        assert_eq!(c.slot(), 0);
        assert_ne!(c, a);
        assert!(!t.is_live(a, None) && t.is_live(c, None));
        assert!(!t.is_live(Handle(0), None));
        assert!(!t.is_live(Handle(c.0 & 0x00ff_ffff_ffff_ffff | (9 << 56)), None), "unknown kind");
        assert_eq!(t.live_count(), 2);
    }
}
