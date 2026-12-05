//! The ids of the water's scene resources: [`WaveFieldId`] and [`WaterMaskId`], the same kind of
//! generation-checked `Copy` id as the crate's other resources (`src/ids.rs`), usable with its
//! slot table.
//!
//! The browser version hands out the GPU objects themselves (a `WaveField`, a `WaterMask` holding
//! its texture view); here the scene owns them and a water surface names them by id, as every
//! other resource of the scene is named.

use crate::ids::SlotId;

/// A wave field made by the scene (`Scene::create_wave_field`). A slot index and the slot's
/// generation: an id of a field that was destroyed names nothing, even when its slot is reused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WaveFieldId {
    pub(crate) index: u32,
    pub(crate) generation: u32,
}

/// The GPU picture of a [`crate::WaterCoverage`] made by the scene (`Scene::create_water_mask`),
/// named by a [`crate::WaterMask`]. A slot index and the slot's generation, as [`WaveFieldId`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WaterMaskId {
    pub(crate) index: u32,
    pub(crate) generation: u32,
}

impl WaveFieldId {
    /// The id as 64 bits: generation (high 32) and slot (low 32).
    pub fn to_bits(self) -> u64 {
        (u64::from(self.generation) << 32) | u64::from(self.index)
    }

    /// The id from [`to_bits`](Self::to_bits) (an id that was never handed out names nothing;
    /// calls with it do nothing).
    pub fn from_bits(bits: u64) -> Self {
        Self { index: bits as u32, generation: (bits >> 32) as u32 }
    }
}

impl WaterMaskId {
    /// The id as 64 bits: generation (high 32) and slot (low 32).
    pub fn to_bits(self) -> u64 {
        (u64::from(self.generation) << 32) | u64::from(self.index)
    }

    /// The id from [`to_bits`](Self::to_bits) (an id that was never handed out names nothing;
    /// calls with it do nothing).
    pub fn from_bits(bits: u64) -> Self {
        Self { index: bits as u32, generation: (bits >> 32) as u32 }
    }
}

impl SlotId for WaveFieldId {
    fn new(index: u32, generation: u32) -> Self {
        Self { index, generation }
    }
    fn index(self) -> u32 {
        self.index
    }
    fn generation(self) -> u32 {
        self.generation
    }
}

impl SlotId for WaterMaskId {
    fn new(index: u32, generation: u32) -> Self {
        Self { index, generation }
    }
    fn index(self) -> u32 {
        self.index
    }
    fn generation(self) -> u32 {
        self.generation
    }
}

#[cfg(test)]
mod tests {
    use super::{WaterMaskId, WaveFieldId};
    use crate::ids::Slots;

    #[test]
    fn water_ids_round_trip_through_64_bits_and_go_stale_in_the_slot_table() {
        let id = WaveFieldId { index: 7, generation: 3 };
        assert_eq!(id.to_bits(), (3u64 << 32) | 7);
        assert_eq!(WaveFieldId::from_bits(id.to_bits()), id);
        let mask = WaterMaskId { index: 2, generation: 9 };
        assert_eq!(WaterMaskId::from_bits(mask.to_bits()), mask);
        let mut slots: Slots<WaveFieldId, &str> = Slots::default();
        let a = slots.insert("a");
        assert_eq!(slots.remove(a), Some("a"));
        let b = slots.insert("b");
        assert_eq!((b.index, slots.get(a)), (a.index, None));
        let mut masks: Slots<WaterMaskId, u8> = Slots::default();
        let m = masks.insert(1);
        assert_eq!(masks.get(m), Some(&1));
    }
}
