//! The engine handle the application holds, and the offline renderer.
//!
//! Every method of [`AudioEngine`] only puts a small command into a bounded,
//! preallocated queue (`try_send`) and returns at once: the application never
//! waits for the audio thread. The audio thread takes the commands out at the
//! start of each block it renders.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use glam::Vec3;

use crate::api::{
    Ambience, AudioError, Bus, EmitterId, ListenerPose, OneShot, OutputConfig, OutputState,
    Placement, SAMPLE_RATE, Stats, Variation, Voice,
};
use crate::mixer::Mixer;
use crate::ring::{TeeReader, tee_pair};
use crate::spatial::RearCue;

/// Capacity of the command queue. At 90 updates per second of the pose and
/// of a dozen emitter positions, the audio thread (which empties the queue
/// before each block it renders: on every server request, a few
/// milliseconds apart at the default latency, or every 5 ms while no stream
/// is open) never sees more than a few dozen commands at once. Commands sent
/// to a full queue are dropped and counted in [`Stats::dropped_commands`].
const QUEUE_CAPACITY: usize = 4096;

/// A request from the application to the audio thread. Plain data only, so that
/// nothing is freed on the audio thread.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Command {
    Listener(ListenerPose),
    Create {
        id: u32,
        voice: Voice,
        position: Vec3,
        variation: Variation,
    },
    Move {
        id: u32,
        position: Vec3,
    },
    SetVoice {
        id: u32,
        voice: Voice,
    },
    Intensity {
        id: u32,
        value: f32,
    },
    WingPhase {
        id: u32,
        phase: f32,
        beats_per_second: f32,
    },
    Remove {
        id: u32,
    },
    Play {
        sound: OneShot,
        placement: Placement,
        seed: u64,
    },
    Ambience(Ambience),
    Locomotion(f32),
    Volume(Bus, f32),
    RearCue(RearCue),
}

/// State shared between the handle and the audio thread: atomics only on the
/// audio thread's side (the sink name is written only when a stream is
/// (re)created, never while rendering).
///
/// The fields mirror [`Stats`] (times in microseconds instead of
/// milliseconds, the CPU load in thousandths, the peak and limiter readings
/// as `f32` bit patterns so that they fit an atomic).
#[derive(Debug, Default)]
pub(crate) struct Shared {
    /// [`OutputState`] as a number (see `state_to_u32`).
    pub state: AtomicU32,
    pub latency_us: AtomicU32,
    pub queued_us: AtomicU32,
    pub sink_latency_us: AtomicU32,
    pub target_queue_us: AtomicU32,
    pub underruns: AtomicU64,
    pub active_voices: AtomicU32,
    pub active_emitters: AtomicU32,
    pub cpu_load_milli: AtomicU32,
    pub render_max_us: AtomicU32,
    pub frames: AtomicU64,
    pub dropped: AtomicU64,
    pub reconnects: AtomicU32,
    pub peak_bits: AtomicU32,
    pub limiter_db_bits: AtomicU32,
    /// Set by the handle to end the audio thread.
    pub stop: AtomicBool,
    pub sink_name: Mutex<Option<String>>,
}

impl Shared {
    /// Publishes the output state.
    pub fn set_state(&self, s: OutputState) {
        self.state.store(state_to_u32(s), Ordering::Relaxed);
    }

    /// Raises the stored peak to `v` if larger.
    pub fn note_peak(&self, v: f32) {
        let _ = self
            .peak_bits
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |old| {
                (v > f32::from_bits(old)).then_some(v.to_bits())
            });
    }

    /// Raises the stored limiter reduction to `db` if larger.
    pub fn note_limiter(&self, db: f32) {
        let _ = self
            .limiter_db_bits
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |old| {
                (db > f32::from_bits(old)).then_some(db.to_bits())
            });
    }
}

fn state_to_u32(s: OutputState) -> u32 {
    match s {
        OutputState::Offline => 0,
        OutputState::Connecting => 1,
        OutputState::Playing => 2,
        OutputState::HeadsetAbsent => 3,
        OutputState::ServerUnavailable => 4,
        OutputState::Stopped => 5,
    }
}

fn u32_to_state(v: u32) -> OutputState {
    match v {
        0 => OutputState::Offline,
        1 => OutputState::Connecting,
        2 => OutputState::Playing,
        3 => OutputState::HeadsetAbsent,
        4 => OutputState::ServerUnavailable,
        _ => OutputState::Stopped,
    }
}

/// The application's handle on the audio engine. All methods return immediately;
/// they never block on the audio thread. The handle can be shared between
/// threads (`&self` methods, `Send + Sync`).
///
/// Dropping the handle (or calling [`AudioEngine::close`]) stops the audio
/// thread and removes the stream from the server.
#[derive(Debug)]
pub struct AudioEngine {
    tx: SyncSender<Command>,
    shared: Arc<Shared>,
    next_id: AtomicU32,
    next_seed: AtomicU64,
    thread: Option<JoinHandle<()>>,
    tee: Option<TeeReader>,
}

impl AudioEngine {
    /// Opens the output described by `config` and starts the audio thread.
    ///
    /// With [`crate::OutputTarget::Headset`] (the default) this fails with
    /// [`AudioError::HeadsetNotFound`] when the headset's headphones are not
    /// connected; [`crate::OutputTarget::HeadsetOrDefault`] falls back to the
    /// system's default sink instead. Fails with [`AudioError::NoServer`]
    /// when no sound server is running. Once open, the engine survives the
    /// headset being unplugged and the server restarting: it keeps running in
    /// time and reconnects (see [`Stats::state`]).
    pub fn open(config: OutputConfig) -> Result<AudioEngine, AudioError> {
        let (tx, rx) = sync_channel(QUEUE_CAPACITY);
        let shared = Arc::new(Shared::default());
        shared.set_state(OutputState::Connecting);
        let (tee_writer, tee_reader) = if config.tee {
            let (w, r) = tee_pair(SAMPLE_RATE as usize * 2 * 4);
            (Some(w), Some(r))
        } else {
            (None, None)
        };
        let mixer = Mixer::new(&config);
        let thread = crate::output::start(config, mixer, rx, shared.clone(), tee_writer)?;
        Ok(AudioEngine {
            tx,
            shared,
            next_id: AtomicU32::new(1),
            next_seed: AtomicU64::new(1),
            thread: Some(thread),
            tee: tee_reader,
        })
    }

    /// An engine without any output: the returned [`OfflineRenderer`]
    /// renders on demand, as fast as the processor allows, with exactly the
    /// processing used for live output. For tests and for writing WAV
    /// files. `config.target` and the latency are ignored.
    pub fn offline(config: &OutputConfig) -> (AudioEngine, OfflineRenderer) {
        let (tx, rx) = sync_channel(QUEUE_CAPACITY);
        let shared = Arc::new(Shared::default());
        shared.set_state(OutputState::Offline);
        let engine = AudioEngine {
            tx,
            shared: shared.clone(),
            next_id: AtomicU32::new(1),
            next_seed: AtomicU64::new(1),
            thread: None,
            tee: None,
        };
        let renderer = OfflineRenderer {
            mixer: Mixer::new(config),
            rx,
            shared,
        };
        (engine, renderer)
    }

    fn send(&self, cmd: Command) {
        match self.tx.try_send(cmd) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => {
                self.shared.dropped.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    /// Sets the listener's head pose (call at the tracking rate, for example
    /// 90 Hz). The audio thread smooths between updates.
    pub fn set_listener_pose(&self, pose: ListenerPose) {
        self.send(Command::Listener(pose));
    }

    /// Creates a positional emitter that sounds until it is removed, at
    /// `position` (world coordinates, metres). Animals start calling after a
    /// short random pause, so that several created at once do not call in
    /// unison.
    ///
    /// At most 48 emitters live at once, at most 8 of them [`Voice::Avian`]
    /// (the mixer's preallocated slots and voices; nothing is allocated on
    /// the audio thread). A creation beyond those limits is silently ignored:
    /// the returned id then names no emitter, and the ignored creation is NOT
    /// counted in [`Stats::dropped_commands`] (which counts only commands lost
    /// to a full queue).
    pub fn create_emitter(&self, voice: Voice, position: Vec3, variation: Variation) -> EmitterId {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.send(Command::Create {
            id,
            voice,
            position,
            variation,
        });
        EmitterId(id)
    }

    /// Moves an emitter. Call as often as it moves (up to the frame rate);
    /// movement is smoothed.
    pub fn set_emitter_position(&self, id: EmitterId, position: Vec3) {
        self.send(Command::Move { id: id.0, position });
    }

    /// Changes an emitter's voice, for example from
    /// [`Voice::Animal`] to [`Voice::AnimalHeld`] when the animal is picked
    /// up. A change between different kinds of voice cross-fades. A change to
    /// [`Voice::Avian`] while all eight Avian voices are in use leaves the
    /// emitter silent (alive, but with no voice), uncounted.
    pub fn set_emitter_voice(&self, id: EmitterId, voice: Voice) {
        self.send(Command::SetVoice { id: id.0, voice });
    }

    /// Sets an emitter's intensity, 0..1 (default 0.3). For the Avian, a
    /// high value (about 1) makes Her presence fuller and brighter, for
    /// when She hovers in front of the player; for animals it makes calls
    /// a little more frequent and louder.
    pub fn set_emitter_intensity(&self, id: EmitterId, value: f32) {
        self.send(Command::Intensity {
            id: id.0,
            value: value.clamp(0.0, 1.0),
        });
    }

    /// Gives the Avian's wing-beat phase: `phase` in cycles (0..1, where 0
    /// is the top of the wing stroke, the start of the downstroke, and 0.5
    /// the bottom) and the current beat rate. The audio thread runs the phase
    /// on by itself between updates and follows the given values smoothly,
    /// so updating at the frame rate (or even a few times a second) keeps the
    /// whooshes in step with the animation. Without any update She flaps at
    /// 2.2 beats per second.
    pub fn set_wing_phase(&self, id: EmitterId, phase: f32, beats_per_second: f32) {
        self.send(Command::WingPhase {
            id: id.0,
            phase: phase.rem_euclid(1.0),
            beats_per_second: beats_per_second.clamp(0.0, 20.0),
        });
    }

    /// Removes an emitter (it fades out over about 60 ms).
    pub fn remove_emitter(&self, id: EmitterId) {
        self.send(Command::Remove { id: id.0 });
    }

    /// Plays a one-shot sound. Each call gets its own small random variation.
    pub fn play(&self, sound: OneShot, placement: Placement) {
        let seed = self.next_seed.fetch_add(1, Ordering::Relaxed);
        self.send(Command::Play {
            sound,
            placement,
            seed: seed.wrapping_mul(0x2545_F491_4F6C_DD1D),
        });
    }

    /// Changes the background soundscape (cross-fades over about two
    /// seconds; the reverberation changes with it).
    pub fn set_ambience(&self, ambience: Ambience) {
        self.send(Command::Ambience(ambience));
    }

    /// The player's walking speed in metres per second: while it is above
    /// about 0.2 m/s, footsteps sound at a matching pace (about 1.8 steps per
    /// second at 1.4 m/s). 0 stops them.
    pub fn set_locomotion_speed(&self, metres_per_second: f32) {
        self.send(Command::Locomotion(metres_per_second.max(0.0)));
    }

    /// Sets a volume (linear gain, 0..2; 1 is the designed level). Changes
    /// are smoothed.
    pub fn set_volume(&self, bus: Bus, gain: f32) {
        self.send(Command::Volume(bus, gain.clamp(0.0, 2.0)));
    }

    /// Changes the rear cue (how much duller and quieter sources behind the
    /// listener are; see [`RearCue`]). Changes are smoothed.
    pub fn set_rear_cue(&self, rear: RearCue) {
        self.send(Command::RearCue(RearCue {
            high_cut_db: rear.high_cut_db.clamp(0.0, 30.0),
            level_db: rear.level_db.clamp(0.0, 12.0),
        }));
    }

    /// Current statistics. Resets the peak and limiter readings.
    pub fn stats(&self) -> Stats {
        let s = &self.shared;
        let us = |a: &AtomicU32| a.load(Ordering::Relaxed) as f32 / 1000.0;
        Stats {
            state: u32_to_state(s.state.load(Ordering::Relaxed)),
            sink_name: s.sink_name.lock().map(|g| g.clone()).unwrap_or(None),
            latency_ms: us(&s.latency_us),
            queued_ms: us(&s.queued_us),
            sink_latency_ms: us(&s.sink_latency_us),
            target_queue_ms: us(&s.target_queue_us),
            underruns: s.underruns.load(Ordering::Relaxed),
            active_voices: s.active_voices.load(Ordering::Relaxed),
            active_emitters: s.active_emitters.load(Ordering::Relaxed),
            cpu_load: s.cpu_load_milli.load(Ordering::Relaxed) as f32 / 1000.0,
            render_max_us: s.render_max_us.load(Ordering::Relaxed),
            frames_rendered: s.frames.load(Ordering::Relaxed),
            dropped_commands: s.dropped.load(Ordering::Relaxed),
            reconnects: s.reconnects.load(Ordering::Relaxed),
            peak: f32::from_bits(s.peak_bits.swap(0, Ordering::Relaxed)),
            limiter_db: f32::from_bits(s.limiter_db_bits.swap(0, Ordering::Relaxed)),
        }
    }

    /// The reader of the copy of the output, when the engine was opened with
    /// [`OutputConfig::tee`]. The copy holds about four seconds; read it
    /// regularly (for example once per frame).
    pub fn take_tee(&mut self) -> Option<TeeReader> {
        self.tee.take()
    }

    /// Stops the audio thread and removes the stream from the server.
    pub fn close(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        self.shared.set_state(OutputState::Stopped);
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Renders an offline engine's output on demand (see
/// [`AudioEngine::offline`]).
#[derive(Debug)]
pub struct OfflineRenderer {
    mixer: Mixer,
    rx: Receiver<Command>,
    shared: Arc<Shared>,
}

impl OfflineRenderer {
    /// Applies the commands sent so far, then renders `out.len() / 2` frames
    /// of interleaved stereo (left, right, left, ...).
    pub fn render(&mut self, out: &mut [f32]) {
        while let Ok(cmd) = self.rx.try_recv() {
            self.mixer.apply(cmd);
        }
        self.mixer.render(out, &self.shared);
        self.shared
            .frames
            .fetch_add(out.len() as u64 / 2, Ordering::Relaxed);
    }

    /// Renders `frames` frames into a new vector (interleaved stereo).
    pub fn render_frames(&mut self, frames: usize) -> Vec<f32> {
        let mut v = vec![0.0; frames * 2];
        self.render(&mut v);
        v
    }
}

/// Lets the audio thread take commands and render.
pub(crate) fn drain(mixer: &mut Mixer, rx: &Receiver<Command>) {
    while let Ok(cmd) = rx.try_recv() {
        mixer.apply(cmd);
    }
}
