//! Positional headphone audio, played through the headset's built-in
//! headphones.
//!
//! In this repository the crate is TOOL-ONLY: `codebrix-hmd-tool` uses it for
//! the cue sounds of its guided hardware sessions (`hmd-tool led-check`: test
//! tones, animal calls as phase markers, the hand-over and win sounds). No
//! library crate depends on it and it is never part of the shipped library.
//! It was written for a VR game that is not part of this repository, and its
//! interface keeps that game's vocabulary (animal species, the Avian, a
//! forest and a temple ambience, footsteps, points and win sounds); "the
//! application" below is whatever program drives the engine.
//!
//! * **Output**: a 48 kHz stereo stream to the headset's sink on the
//!   PipeWire/PulseAudio sound server, spoken to with the native protocol
//!   (pure Rust, through the `pulseaudio` crate). The headset sink is found
//!   by its USB id (04e8:7083), never by its name; the system's default sink
//!   and every other setting are left alone. About 20 ms of latency (see
//!   [`OutputConfig::latency_ms`]). The id is the Samsung HMD Odyssey's (2017)
//!   USB audio device and is fixed in this crate (`output/pulse.rs`), not
//!   taken from the headset profile (which lists the same device for its
//!   udev rules): a headset of the family with another audio device needs it
//!   changed there, or [`OutputTarget::Sink`] / [`OutputTarget::DefaultSink`].
//! * **Spatialisation** (see [`spatial`]): interaural time and level
//!   differences, head shadow, distance attenuation and air absorption,
//!   gentle front/back and elevation colouring, a reverberation whose
//!   direct-to-reverberant ratio tells distance; driven by the head pose.
//! * **Sounds**, all generated: one voice per animal species (and a calmer
//!   variant while carried), the Avian's wing beats and shimmer, forest and
//!   temple ambiences, footsteps and interface sounds.
//!
//! # Map (in reading order)
//!
//! * `api`: the value types the application names and is told (species,
//!   voices, one-shots, placements, output targets, statistics, errors);
//! * `engine`: [`AudioEngine`], the handle (every call a queued command),
//!   and [`OfflineRenderer`] for tests and WAV files;
//! * `mixer`: owns every voice, applies the commands, renders blocks;
//! * [`spatial`]: the binaural head model; `reverb`: the shared reverberator;
//! * `synth`: the generated sounds (animal voices, the Avian, ambiences,
//!   one-shots and test signals), on the building blocks of `dsp`;
//! * `output`: the audio thread and its small client of the PulseAudio
//!   native protocol (`output/pulse.rs`, where the headset sink is
//!   recognised); `ring`: the lock-free copy of the output ([`TeeReader`]);
//! * [`wav`] and [`analysis`]: writing and measuring rendered audio (used by
//!   this crate's tests).
//!
//! # Use
//!
//! ```no_run
//! use codebrix_hmd_audio::{AudioEngine, OutputConfig, Voice, Species, Variation, Ambience,
//!                 ListenerPose, OneShot, Placement};
//! use glam::{Quat, Vec3};
//!
//! let audio = AudioEngine::open(OutputConfig::default())?;
//! audio.set_ambience(Ambience::Forest);
//! let fox = audio.create_emitter(Voice::Animal(Species::Fox),
//!                                Vec3::new(10.0, 0.3, -20.0), Variation::from_seed(1));
//! // Every frame (90 Hz):
//! audio.set_listener_pose(ListenerPose::new(Vec3::new(0.0, 1.7, 0.0), Quat::IDENTITY));
//! // When the fox is picked up:
//! audio.play(OneShot::PickUp, Placement::CENTRE);
//! audio.set_emitter_voice(fox, Voice::AnimalHeld(Species::Fox));
//! # Ok::<(), codebrix_hmd_audio::AudioError>(())
//! ```
//!
//! No method of [`AudioEngine`] blocks: each puts a small command into a
//! bounded queue and returns. The audio thread renders what the server asks
//! for, taking the commands at the start of each block.
//!
//! # Coordinates
//!
//! World coordinates in metres, +X right, +Y up, -Z forward (as in
//! codebrix-hmd-core). The listener pose is the centre of the head.

#![warn(missing_docs)]

pub mod analysis;
mod api;
mod dsp;
mod engine;
mod mixer;
mod output;
mod reverb;
mod ring;
pub mod spatial;
mod synth;
pub mod wav;

pub use api::{
    Ambience, AudioError, Bus, EmitterId, ListenerPose, OneShot, OutputConfig, OutputState,
    OutputTarget, Placement, SAMPLE_RATE, SinkDescription, Species, Stats, Variation, Voice,
};
pub use engine::{AudioEngine, OfflineRenderer};
pub use output::{MonitorCapture, list_sinks, list_sinks_at};
pub use ring::TeeReader;
pub use spatial::RearCue;
