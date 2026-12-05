//! Handle-like ids of the scene's resources, and the slot table that hands them out.
//!
//! Every resource (texture, mesh, material, mesh instance, model, model instance, ground) is
//! named by a small `Copy` id: a slot index and the slot's GENERATION. Destroying a resource
//! frees its slot and raises the generation, so an old id never names a later resource in the
//! same slot - a call with a stale id finds nothing and does nothing. Each id converts to and
//! from 64 bits ([`TextureId::to_bits`], ...: generation in the high 32 bits, slot in the low
//! 32), which is what a C ABI hands to managed code as a handle.

use std::marker::PhantomData;

macro_rules! handle {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name {
            pub(crate) index: u32,
            pub(crate) generation: u32,
        }

        impl $name {
            /// The id as 64 bits: generation (high 32) and slot (low 32).
            pub fn to_bits(self) -> u64 {
                (u64::from(self.generation) << 32) | u64::from(self.index)
            }

            /// The id from [`to_bits`](Self::to_bits) (an id that was never handed out names
            /// nothing; calls with it do nothing).
            pub fn from_bits(bits: u64) -> Self {
                Self { index: bits as u32, generation: (bits >> 32) as u32 }
            }
        }

        impl SlotId for $name {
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
    };
}

handle!(
    /// A texture made with [`Scene::create_texture`](crate::Scene::create_texture).
    TextureId
);
handle!(
    /// A mesh made with [`Scene::create_mesh`](crate::Scene::create_mesh).
    MeshId
);
handle!(
    /// A lit material made with [`Scene::create_material`](crate::Scene::create_material).
    MaterialId
);
handle!(
    /// A placed mesh made with [`Scene::create_mesh_instance`](crate::Scene::create_mesh_instance).
    MeshInstanceId
);
handle!(
    /// A model added with [`Scene::add_model`](crate::Scene::add_model) or
    /// [`Scene::load_model`](crate::Scene::load_model), or a level-of-detail model.
    ModelId
);
handle!(
    /// A placed model made with [`Scene::create_instance`](crate::Scene::create_instance).
    InstanceId
);
handle!(
    /// A ground made with [`Scene::create_ground`](crate::Scene::create_ground).
    GroundId
);
handle!(
    /// An environment made with [`Scene::create_environment`](crate::Scene::create_environment)
    /// or [`Scene::create_procedural_sky`](crate::Scene::create_procedural_sky).
    EnvironmentId
);
handle!(
    /// A glow layer made with [`Scene::create_glow_layer`](crate::Scene::create_glow_layer).
    GlowLayerId
);
handle!(
    /// A particle system made with
    /// [`Scene::create_particle_system`](crate::Scene::create_particle_system).
    ParticleSystemId
);
handle!(
    /// A water surface added with
    /// [`Scene::create_water_surface`](crate::Scene::create_water_surface).
    WaterSurfaceId
);
handle!(
    /// A sprite canvas made with
    /// [`Scene::create_sprite_canvas`](crate::Scene::create_sprite_canvas).
    SpriteCanvasId
);

/// What the slot table needs of an id type.
pub(crate) trait SlotId: Copy {
    fn new(index: u32, generation: u32) -> Self;
    fn index(self) -> u32;
    fn generation(self) -> u32;
}

/// A table of values named by generation-checked ids.
pub(crate) struct Slots<K: SlotId, T> {
    values: Vec<Option<T>>,
    generations: Vec<u32>,
    free: Vec<u32>,
    live: usize,
    _id: PhantomData<K>,
}

impl<K: SlotId, T> Default for Slots<K, T> {
    fn default() -> Self {
        Slots { values: Vec::new(), generations: Vec::new(), free: Vec::new(), live: 0, _id: PhantomData }
    }
}

impl<K: SlotId, T> Slots<K, T> {
    /// Stores a value and returns its new id.
    pub(crate) fn insert(&mut self, value: T) -> K {
        self.live += 1;
        match self.free.pop() {
            Some(index) => {
                self.values[index as usize] = Some(value);
                K::new(index, self.generations[index as usize])
            }
            None => {
                self.values.push(Some(value));
                self.generations.push(0);
                K::new(self.values.len() as u32 - 1, 0)
            }
        }
    }

    /// The value of a live id.
    pub(crate) fn get(&self, id: K) -> Option<&T> {
        let index = id.index() as usize;
        if self.generations.get(index) != Some(&id.generation()) {
            return None;
        }
        self.values.get(index)?.as_ref()
    }

    /// The value of a live id, to change it.
    pub(crate) fn get_mut(&mut self, id: K) -> Option<&mut T> {
        let index = id.index() as usize;
        if self.generations.get(index) != Some(&id.generation()) {
            return None;
        }
        self.values.get_mut(index)?.as_mut()
    }

    /// Takes a live id's value out; its id is never valid again.
    pub(crate) fn remove(&mut self, id: K) -> Option<T> {
        let index = id.index() as usize;
        if self.generations.get(index) != Some(&id.generation()) {
            return None;
        }
        let value = self.values.get_mut(index)?.take()?;
        self.generations[index] = self.generations[index].wrapping_add(1);
        self.free.push(id.index());
        self.live -= 1;
        Some(value)
    }

    /// The number of live values.
    pub(crate) fn len(&self) -> usize {
        self.live
    }

    /// Every live (id, value).
    pub(crate) fn iter(&self) -> impl Iterator<Item = (K, &T)> {
        self.values.iter().enumerate().filter_map(|(i, v)| v.as_ref().map(|v| (K::new(i as u32, self.generations[i]), v)))
    }

    /// Every live (id, value), to change them.
    pub(crate) fn iter_mut(&mut self) -> impl Iterator<Item = (K, &mut T)> {
        let generations = &self.generations;
        self.values.iter_mut().enumerate().filter_map(move |(i, v)| v.as_mut().map(|v| (K::new(i as u32, generations[i]), v)))
    }
}

#[cfg(test)]
mod tests {
    use super::{Slots, TextureId};

    #[test]
    fn a_stale_id_names_nothing_even_when_its_slot_is_reused() {
        let mut slots: Slots<TextureId, &str> = Slots::default();
        let a = slots.insert("a");
        let b = slots.insert("b");
        assert_eq!(slots.remove(a), Some("a"));
        assert_eq!(slots.get(a), None);
        let c = slots.insert("c");
        assert_eq!(c.index, a.index, "the slot is reused");
        assert_eq!(slots.get(a), None, "with a new generation");
        assert_eq!(slots.get(c), Some(&"c"));
        assert_eq!(slots.remove(a), None);
        assert_eq!(slots.len(), 2);
        assert_eq!(slots.iter().map(|(_, v)| *v).collect::<Vec<_>>(), vec!["c", "b"]);
        assert_eq!(slots.get(b), Some(&"b"));
    }

    #[test]
    fn ids_round_trip_through_64_bits() {
        let id = TextureId { index: 7, generation: 3 };
        assert_eq!(id.to_bits(), (3u64 << 32) | 7);
        assert_eq!(TextureId::from_bits(id.to_bits()), id);
    }
}
