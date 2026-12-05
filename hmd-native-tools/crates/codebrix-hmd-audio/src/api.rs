//! The public value types of the audio interface: what the application names
//! (species, voices, one-shot sounds, placements, buses, poses) and what it
//! is told (sinks, statistics, errors).

use std::fmt;

use glam::{Quat, Vec3};

/// The sample rate of everything this crate renders, in frames per second.
pub const SAMPLE_RATE: u32 = 48_000;

/// The sample rate as a float, for the signal processing.
pub(crate) const SR: f32 = SAMPLE_RATE as f32;

/// The small animals of the game this crate was written for (see the crate
/// documentation); `hmd-tool led-check` uses their calls as phase markers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Species {
    /// Raccoon: a chattering, churring trill.
    Raccoon,
    /// Bunny: tiny, light sniffs and high squeaks (the smallest voice).
    Bunny,
    /// Fox: short bright yips in twos and threes.
    Fox,
    /// Deer: a low, voiced bleat and an occasional snort (the largest voice).
    Deer,
    /// Beaver: gnawing scrapes and now and then a tail slap with a splash.
    Beaver,
}

impl Species {
    /// All species, in a fixed order.
    pub const ALL: [Species; 5] = [
        Species::Raccoon,
        Species::Bunny,
        Species::Fox,
        Species::Deer,
        Species::Beaver,
    ];

    /// The lower-case English name ("raccoon", "bunny", ...).
    pub fn name(self) -> &'static str {
        match self {
            Species::Raccoon => "raccoon",
            Species::Bunny => "bunny",
            Species::Fox => "fox",
            Species::Deer => "deer",
            Species::Beaver => "beaver",
        }
    }

    /// The species with the given lower-case name, if any.
    pub fn from_name(name: &str) -> Option<Species> {
        Species::ALL
            .into_iter()
            .find(|s| s.name().eq_ignore_ascii_case(name))
    }
}

impl fmt::Display for Species {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// What a positional emitter sounds like. An emitter keeps sounding (calls
/// at irregular intervals, continuous wing beats) until it is removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Voice {
    /// An animal waiting to be found: short, transient-rich calls repeated at
    /// irregular intervals.
    Animal(Species),
    /// The same animal while it is being carried: softer, slower and calmer
    /// ("content"). Switching an emitter between [`Voice::Animal`] and
    /// [`Voice::AnimalHeld`] of the same species keeps the individual's pitch
    /// and timing variation.
    AnimalHeld(Species),
    /// The Avian: wing-beat whooshes that follow the phase given with
    /// [`crate::AudioEngine::set_wing_phase`], and a gentle shimmering presence
    /// that grows with [`crate::AudioEngine::set_emitter_intensity`] (use a
    /// higher intensity while She hovers in front of the player).
    Avian,
    /// Test signal: bursts of pink noise (broadband, the easiest sound to
    /// localise), for checking the spatialisation by ear.
    TestNoise,
}

/// Per-individual variation, so that two animals of one species do not
/// sound identical. [`Variation::from_seed`] derives a natural spread from a
/// number (for example the animal's index in the level).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Variation {
    /// Seed of the voice's random choices (call timing, small details).
    pub seed: u64,
    /// Pitch offset in semitones (about -2..2 sounds natural).
    pub pitch_semitones: f32,
    /// Tempo factor: 1 is the species' normal pace, 1.2 is 20 % livelier.
    pub tempo: f32,
    /// Level offset in decibels.
    pub level_db: f32,
}

impl Variation {
    /// No variation at all: seed 0, normal pitch, tempo and level.
    pub const NONE: Variation = Variation {
        seed: 0,
        pitch_semitones: 0.0,
        tempo: 1.0,
        level_db: 0.0,
    };

    /// A natural spread derived from `seed`: pitch within +-1.5 semitones,
    /// tempo within 0.85..1.15, level within +-1.5 dB.
    pub fn from_seed(seed: u64) -> Variation {
        let mut rng = crate::dsp::Rng::new(seed ^ 0x0005_EEDF_0A11_u64);
        Variation {
            seed,
            pitch_semitones: rng.range(-1.5, 1.5),
            tempo: rng.range(0.85, 1.15),
            level_db: rng.range(-1.5, 1.5),
        }
    }
}

impl Default for Variation {
    fn default() -> Self {
        Variation::NONE
    }
}

/// A sound that plays once and ends by itself.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum OneShot {
    /// One footstep on the forest floor (soft thud, leaf crunch). See also
    /// [`crate::AudioEngine::set_locomotion_speed`], which produces footsteps
    /// automatically while the player moves.
    Footstep,
    /// The player has picked up an animal: a bright rising pluck.
    PickUp,
    /// The Avian has accepted the animal: a warm swelling chord with a chime.
    HandOver,
    /// Points scored: a run of chimes whose length and brightness grow with
    /// the number of points (1 to 8 notes).
    Points(u32),
    /// The game is won and the player is carried into the temple: a long
    /// rising shimmer that blooms into a chord (about 6 s: the score's last
    /// chord starts at 3.1 s and lasts 2.9 s, see `synth::oneshots`).
    /// `hmd-tool led-check` plays it when a session is done.
    Win,
    /// A single call of the given species.
    Call(Species),
    /// Test signal: a sine tone with soft edges.
    TestTone {
        /// Frequency in hertz.
        frequency_hz: f32,
        /// Duration in seconds.
        seconds: f32,
    },
    /// Test signal: a burst of pink noise with soft edges.
    TestNoiseBurst {
        /// Duration in seconds.
        seconds: f32,
    },
}

/// Where a one-shot sound plays.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Placement {
    /// Fixed to the head, not spatialised: `pan` -1 is fully left, 0 centred,
    /// 1 fully right (equal-power panning).
    HeadLocked {
        /// Stereo position, -1 (left) to 1 (right).
        pan: f32,
    },
    /// At a point in the world, spatialised like an emitter.
    At(Vec3),
}

impl Placement {
    /// Head-locked and centred.
    pub const CENTRE: Placement = Placement::HeadLocked { pan: 0.0 };
}

/// The background soundscape. Changes cross-fade over about two seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ambience {
    /// No background sound and no room reverberation.
    Silent,
    /// Wind in the trees, rustling leaves and (if enabled in
    /// [`OutputConfig::forest_birds`]) faint distant birds; a short, sparse
    /// outdoor reverberation.
    Forest,
    /// The temple: a calm, slowly breathing drone with rare soft bells, and
    /// a long, calm reverberation.
    Temple,
}

/// A volume control. Gains are linear factors (1 = unchanged, 0 = silent)
/// and change smoothly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bus {
    /// Everything.
    Master,
    /// The background soundscape ([`Ambience`]).
    Ambience,
    /// Emitters, one-shots and footsteps.
    Effects,
}

/// The listener's head pose in world coordinates: +X right, +Y up, -Z
/// forward (the convention of codebrix-hmd-core). The position is the point between
/// the ears; the orientation rotates head coordinates into world
/// coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ListenerPose {
    /// Position of the centre of the head, in metres.
    pub position: Vec3,
    /// Orientation of the head (head to world).
    pub orientation: Quat,
}

impl ListenerPose {
    /// At the origin, looking down -Z.
    pub const IDENTITY: ListenerPose = ListenerPose {
        position: Vec3::ZERO,
        orientation: Quat::IDENTITY,
    };

    /// A pose from a position and an orientation.
    pub fn new(position: Vec3, orientation: Quat) -> ListenerPose {
        ListenerPose {
            position,
            orientation,
        }
    }
}

impl Default for ListenerPose {
    fn default() -> Self {
        ListenerPose::IDENTITY
    }
}

/// Identifies a positional emitter created with
/// [`crate::AudioEngine::create_emitter`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct EmitterId(pub(crate) u32);

/// Which sink (output device) to play to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutputTarget {
    /// The headset's built-in headphones (the headset's USB audio device,
    /// 04e8:7083, as it enumerates; found by that id, never by the sink's
    /// name, which depends on the system); opening fails with
    /// [`AudioError::HeadsetNotFound`] when they are absent.
    Headset,
    /// The headset if present, otherwise the system's default sink. While
    /// playing to the default sink, the headset is looked for every two
    /// seconds and used as soon as it appears.
    HeadsetOrDefault,
    /// The system's default sink.
    DefaultSink,
    /// A sink by its exact name (see [`crate::list_sinks`]).
    Sink(String),
}

/// How to open the output.
#[derive(Debug, Clone, PartialEq)]
pub struct OutputConfig {
    /// Which sink to play to. Default: [`OutputTarget::Headset`].
    pub target: OutputTarget,
    /// Requested latency in milliseconds: the amount of audio the server keeps
    /// queued for the stream (sent as the stream's target length; the server
    /// then asks for data in quarter-latency steps). Default 20 ms (chosen),
    /// which PipeWire's pulse server on the development laptop granted as
    /// about 15 ms of queue plus about 4 ms in the sink (MEASURED with
    /// [`crate::AudioEngine::stats`]; the once-a-second logs of longer runs
    /// of the game this crate was written for show a steady total of 19 ms;
    /// the split into queue and sink was read once and not logged; other
    /// servers may differ). Values below 10 ms are raised to 10 ms.
    pub latency_ms: f32,
    /// The stream's application name as the sound server shows it (the
    /// default, "Forest game", is the name of the game this crate was written
    /// for; `hmd-tool led-check` sets its own).
    pub application_name: String,
    /// Volume of this stream on the server (linear, 0..1). Only this engine's
    /// own stream is affected; device and other streams' volumes are never
    /// touched. Default 1 (the levels are set by the mixer).
    pub stream_volume: f32,
    /// Keep a copy of everything sent to the server, readable with
    /// [`crate::AudioEngine::take_tee`] (for writing what was played to a
    /// file). Default off.
    pub tee: bool,
    /// Add faint distant birds to the forest ambience. Default on.
    pub forest_birds: bool,
    /// The sound server's socket. `None` (the default) finds it the usual
    /// way: `$PULSE_SERVER`, then `$XDG_RUNTIME_DIR/pulse/native`.
    pub server_socket: Option<std::path::PathBuf>,
    /// How much duller and quieter sources behind the listener sound.
    /// Default [`crate::RearCue::DEFAULT`]; can be changed while running
    /// with [`crate::AudioEngine::set_rear_cue`].
    pub rear_cue: crate::RearCue,
}

impl Default for OutputConfig {
    fn default() -> Self {
        OutputConfig {
            target: OutputTarget::Headset,
            latency_ms: 20.0,
            application_name: "Forest game".to_string(),
            stream_volume: 1.0,
            tee: false,
            forest_birds: true,
            server_socket: None,
            rear_cue: crate::RearCue::DEFAULT,
        }
    }
}

/// A sink (output device) as the sound server describes it.
#[derive(Debug, Clone, PartialEq)]
pub struct SinkDescription {
    /// Server index.
    pub index: u32,
    /// Sink name (the stable identifier).
    pub name: String,
    /// Human-readable description.
    pub description: String,
    /// Whether this is the headset's headphones (USB 04e8:7083).
    pub is_headset: bool,
    /// Whether this is the server's default sink.
    pub is_default: bool,
    /// Sample format, for example "s16le".
    pub format: String,
    /// Number of channels.
    pub channels: u8,
    /// Sample rate in hertz.
    pub sample_rate: u32,
    /// The device volume in percent (average over channels); for information
    /// only, this crate never changes it.
    pub volume_percent: f32,
    /// Name of the sink's monitor source, if it has one.
    pub monitor_source: Option<String>,
}

/// The state of the output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputState {
    /// Rendering offline (no server).
    Offline,
    /// Connecting to the sound server or creating the stream.
    Connecting,
    /// The stream is playing.
    Playing,
    /// The headset sink has gone (unplugged); the engine keeps running in
    /// time with the wall clock and reconnects when it returns.
    HeadsetAbsent,
    /// The sound server cannot be reached (for example while it restarts);
    /// the engine keeps running and reconnects.
    ServerUnavailable,
    /// The engine has been closed.
    Stopped,
}

/// Statistics of the running engine, from [`crate::AudioEngine::stats`].
#[derive(Debug, Clone, PartialEq)]
pub struct Stats {
    /// Output state.
    pub state: OutputState,
    /// The sink the stream plays to (when playing).
    pub sink_name: Option<String>,
    /// Total output latency the server reports: audio queued for the stream
    /// plus the sink's own latency, in milliseconds (0 until known).
    pub latency_ms: f32,
    /// Audio queued for the stream on the server, in milliseconds.
    pub queued_ms: f32,
    /// The sink's own latency as the server reports it, in milliseconds.
    pub sink_latency_ms: f32,
    /// The server's target length of the stream's queue, in milliseconds.
    pub target_queue_ms: f32,
    /// Underruns the server has reported since the engine was opened.
    pub underruns: u64,
    /// Voices currently sounding (emitters, one-shots, ambience layers).
    pub active_voices: u32,
    /// Emitters currently alive.
    pub active_emitters: u32,
    /// Fraction of real time the audio thread spends rendering (0..1),
    /// averaged over about a second.
    pub cpu_load: f32,
    /// Longest single render of one server request, in microseconds.
    pub render_max_us: u32,
    /// Frames rendered since the engine was opened.
    pub frames_rendered: u64,
    /// Commands dropped because the queue to the audio thread was full.
    pub dropped_commands: u64,
    /// How often the stream has been re-established after a loss.
    pub reconnects: u32,
    /// Highest absolute output sample value since the last call to
    /// [`crate::AudioEngine::stats`] (1.0 is full scale).
    pub peak: f32,
    /// Largest gain reduction applied by the output limiter since the last
    /// call, in decibels (0 = the limiter never acted).
    pub limiter_db: f32,
}

/// Errors from opening the output or talking to the sound server.
#[derive(Debug)]
pub enum AudioError {
    /// No sound server socket could be found or connected to.
    NoServer(String),
    /// The headset's headphones are not among the server's sinks.
    HeadsetNotFound {
        /// Names of the sinks that are present.
        available: Vec<String>,
    },
    /// The requested sink does not exist.
    SinkNotFound(String),
    /// The server refused a request or sent something unexpected.
    Protocol(String),
    /// An input/output error (for example writing a WAV file).
    Io(std::io::Error),
}

impl fmt::Display for AudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AudioError::NoServer(s) => write!(f, "no sound server: {s}"),
            AudioError::HeadsetNotFound { available } => write!(
                f,
                "the headset's headphones (USB 04e8:7083) are not connected; sinks present: {}",
                available.join(", ")
            ),
            AudioError::SinkNotFound(s) => write!(f, "no sink named {s}"),
            AudioError::Protocol(s) => write!(f, "sound server protocol: {s}"),
            AudioError::Io(e) => write!(f, "i/o: {e}"),
        }
    }
}

impl std::error::Error for AudioError {}

impl From<std::io::Error> for AudioError {
    fn from(e: std::io::Error) -> Self {
        AudioError::Io(e)
    }
}

impl From<pulseaudio::protocol::ProtocolError> for AudioError {
    fn from(e: pulseaudio::protocol::ProtocolError) -> Self {
        match e {
            pulseaudio::protocol::ProtocolError::Io(io) => AudioError::Io(io),
            other => AudioError::Protocol(format!("{other:?}")),
        }
    }
}
