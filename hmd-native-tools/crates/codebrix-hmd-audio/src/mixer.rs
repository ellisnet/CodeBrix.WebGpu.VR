//! The mixer: owns every voice, applies the application's commands, renders blocks.
//!
//! All storage (emitter and one-shot slots with their delay lines) is
//! allocated in [`Mixer::new`]; applying commands and rendering allocate
//! nothing and take no locks.

use std::f32::consts::FRAC_PI_4;
use std::sync::atomic::Ordering;

use glam::{Quat, Vec3};

use crate::api::{Ambience, Bus, ListenerPose, OutputConfig, Placement, SR, Variation, Voice};
use crate::dsp::{PinkFilter, Rng, Smoothed, env_hump, gain_to_db};
use crate::engine::{Command, Shared};
use crate::reverb::Reverb;
use crate::spatial::{RearCue, SUB_BLOCK, Spatializer};
use crate::synth::Performer;
use crate::synth::ambience::{Soundscape, reverb_settings, send_level};
use crate::synth::animals::AnimalVoice;
use crate::synth::avian::AvianVoice;
use crate::synth::oneshots::{footstep, score};

/// Most emitters alive at once.
pub(crate) const MAX_EMITTERS: usize = 48;
/// Most one-shots sounding at once (the oldest is replaced beyond that).
pub(crate) const MAX_ONESHOTS: usize = 24;
/// Output limiter threshold (-1 dBFS). The limiter attacks in about 1 ms and
/// releases over about 150 ms (see `render_block`); after it, samples are
/// clipped at 0.99 as a last guard.
const LIMIT: f32 = 0.891;

/// Pink-noise bursts for listening tests.
#[derive(Debug, Clone)]
struct TestNoise {
    rng: Rng,
    pink: PinkFilter,
    n: u32,
}

impl TestNoise {
    fn render(&mut self, out: &mut [f32]) {
        const ON: f32 = 0.25;
        const PERIOD: u32 = (0.37 * SR) as u32;
        for o in out.iter_mut() {
            let t = self.n as f32 / SR;
            let e = env_hump(t, 0.005, ON);
            *o = self.pink.process(self.rng.bipolar()) * e * 0.35;
            self.n = (self.n + 1) % PERIOD;
        }
    }
}

#[derive(Debug, Clone)]
enum Generator {
    Animal(Box<AnimalVoice>),
    Avian(Box<AvianVoice>),
    Noise(TestNoise),
}

impl Generator {
    fn new(voice: Voice, variation: Variation) -> Generator {
        match voice {
            Voice::Animal(sp) => {
                Generator::Animal(Box::new(AnimalVoice::new(sp, false, variation)))
            }
            Voice::AnimalHeld(sp) => {
                Generator::Animal(Box::new(AnimalVoice::new(sp, true, variation)))
            }
            Voice::Avian => Generator::Avian(Box::new(AvianVoice::new(variation.seed))),
            Voice::TestNoise => Generator::Noise(TestNoise {
                rng: Rng::new(variation.seed),
                pink: PinkFilter::default(),
                n: 0,
            }),
        }
    }

    /// Re-initialises in place (reusing the boxes, so nothing is allocated
    /// on the audio thread); returns false if a new box would be needed.
    fn reinit(&mut self, voice: Voice, variation: Variation) -> bool {
        match (self, voice) {
            (Generator::Animal(b), Voice::Animal(sp)) => {
                **b = AnimalVoice::new(sp, false, variation);
                true
            }
            (Generator::Animal(b), Voice::AnimalHeld(sp)) => {
                **b = AnimalVoice::new(sp, true, variation);
                true
            }
            (Generator::Avian(b), Voice::Avian) => {
                **b = AvianVoice::new(variation.seed);
                true
            }
            (g @ Generator::Noise(_), Voice::TestNoise) => {
                *g = Generator::new(Voice::TestNoise, variation);
                true
            }
            _ => false,
        }
    }

    fn render(&mut self, out: &mut [f32]) {
        match self {
            Generator::Animal(a) => a.render(out),
            Generator::Avian(a) => a.render(out),
            Generator::Noise(n) => n.render(out),
        }
    }
}

/// Spare generator boxes, so that creating emitters never allocates on the
/// audio thread. One pool per kind of box. The boxes are moved between the
/// pools and the emitters (a pointer copy), which is why they are boxed.
#[derive(Debug)]
#[allow(clippy::vec_box)]
struct Pools {
    animals: Vec<Box<AnimalVoice>>,
    avians: Vec<Box<AvianVoice>>,
}

#[derive(Debug)]
struct Emitter {
    id: u32,
    alive: bool,
    voice: Voice,
    variation: Variation,
    source: Option<Generator>,
    spatial: Spatializer,
    position: Vec3,
    gain: f32,
    gain_target: f32,
    gain_step: f32,
    removing: bool,
    pending: Option<Voice>,
}

#[derive(Debug)]
struct Shot {
    active: bool,
    started: u64,
    performer: Performer,
    placement: Placement,
    spatial: Spatializer,
}

/// The mixer. Created on the application's thread (in `AudioEngine::open` or
/// `AudioEngine::offline`), then moved to the audio thread (or kept by the
/// offline renderer).
#[derive(Debug)]
pub(crate) struct Mixer {
    emitters: Vec<Emitter>,
    shots: Vec<Shot>,
    pools: Pools,
    pose: ListenerPose,
    soundscape: Soundscape,
    ambience: Ambience,
    reverb: Reverb,
    send: Smoothed,
    master: Smoothed,
    amb_gain: Smoothed,
    fx_gain: Smoothed,
    steps: Performer,
    step_rng: Rng,
    step_rate: f32,
    step_phase: f32,
    step_pan: f32,
    limiter: f32,
    clock: u64,
    rear: RearCue,
}

impl Mixer {
    /// Allocates every slot and spare generator up front: [`MAX_EMITTERS`]
    /// emitters (each animal emitter takes a pooled animal voice; at most
    /// eight Avian voices exist, and creating a ninth Avian emitter, like any
    /// creation beyond the limits, is ignored, and not counted anywhere: `apply`
    /// has no access to the statistics) and [`MAX_ONESHOTS`] one-shots.
    pub fn new(config: &OutputConfig) -> Mixer {
        let emitters = (0..MAX_EMITTERS)
            .map(|_| Emitter {
                id: 0,
                alive: false,
                voice: Voice::TestNoise,
                variation: Variation::NONE,
                source: None,
                spatial: Spatializer::new(),
                position: Vec3::ZERO,
                gain: 0.0,
                gain_target: 0.0,
                gain_step: 0.0,
                removing: false,
                pending: None,
            })
            .collect();
        let shots = (0..MAX_ONESHOTS)
            .map(|i| Shot {
                active: false,
                started: 0,
                performer: Performer::new(i as u64),
                placement: Placement::CENTRE,
                spatial: Spatializer::new(),
            })
            .collect();
        let pools = Pools {
            animals: (0..MAX_EMITTERS)
                .map(|_| {
                    Box::new(AnimalVoice::new(
                        crate::Species::Bunny,
                        false,
                        Variation::NONE,
                    ))
                })
                .collect(),
            avians: (0..8).map(|_| Box::new(AvianVoice::new(0))).collect(),
        };
        Mixer {
            emitters,
            shots,
            pools,
            pose: ListenerPose::IDENTITY,
            soundscape: Soundscape::new(config.forest_birds),
            ambience: Ambience::Silent,
            reverb: Reverb::new(reverb_settings(Ambience::Silent)),
            send: Smoothed::new(0.0, 1.0),
            master: Smoothed::new(1.0, 0.03),
            amb_gain: Smoothed::new(1.0, 0.03),
            fx_gain: Smoothed::new(1.0, 0.03),
            steps: Performer::new(0x57E9),
            step_rng: Rng::new(0x57E9),
            step_rate: 0.0,
            step_phase: 0.9,
            step_pan: 0.12,
            limiter: 1.0,
            clock: 0,
            rear: config.rear_cue,
        }
    }

    fn take_generator(&mut self, voice: Voice, variation: Variation) -> Option<Generator> {
        match voice {
            Voice::Animal(sp) | Voice::AnimalHeld(sp) => {
                let mut b = self.pools.animals.pop()?;
                *b = AnimalVoice::new(sp, matches!(voice, Voice::AnimalHeld(_)), variation);
                Some(Generator::Animal(b))
            }
            Voice::Avian => {
                let mut b = self.pools.avians.pop()?;
                *b = AvianVoice::new(variation.seed);
                Some(Generator::Avian(b))
            }
            Voice::TestNoise => Some(Generator::new(voice, variation)),
        }
    }

    fn return_generator(&mut self, g: Option<Generator>) {
        match g {
            Some(Generator::Animal(b)) => self.pools.animals.push(b),
            Some(Generator::Avian(b)) => self.pools.avians.push(b),
            _ => {}
        }
    }

    fn find(&mut self, id: u32) -> Option<usize> {
        self.emitters.iter().position(|e| e.alive && e.id == id)
    }

    /// Applies one command from the application.
    pub fn apply(&mut self, cmd: Command) {
        match cmd {
            Command::Listener(p) => self.pose = p,
            Command::Create {
                id,
                voice,
                position,
                variation,
            } => {
                let Some(slot) = self.emitters.iter().position(|e| !e.alive) else {
                    return;
                };
                let Some(fresh) = self.take_generator(voice, variation) else {
                    return;
                };
                let old = self.emitters[slot].source.take();
                self.return_generator(old);
                let e = &mut self.emitters[slot];
                e.id = id;
                e.alive = true;
                e.voice = voice;
                e.variation = variation;
                e.source = Some(fresh);
                e.spatial.reset();
                e.position = position;
                e.gain = 0.0;
                e.gain_target = 1.0;
                e.gain_step = 1.0 / (0.02 * SR);
                e.removing = false;
                e.pending = None;
            }
            Command::Move { id, position } => {
                if let Some(i) = self.find(id) {
                    self.emitters[i].position = position;
                }
            }
            Command::SetVoice { id, voice } => {
                if let Some(i) = self.find(id) {
                    let e = &mut self.emitters[i];
                    match (&mut e.source, e.voice, voice) {
                        (
                            Some(Generator::Animal(a)),
                            Voice::Animal(s1) | Voice::AnimalHeld(s1),
                            Voice::Animal(s2) | Voice::AnimalHeld(s2),
                        ) if s1 == s2 => {
                            a.set_held(matches!(voice, Voice::AnimalHeld(_)));
                            e.voice = voice;
                        }
                        _ if e.voice == voice => {}
                        _ => {
                            e.pending = Some(voice);
                            e.gain_target = 0.0;
                            e.gain_step = 1.0 / (0.03 * SR);
                        }
                    }
                }
            }
            Command::Intensity { id, value } => {
                if let Some(i) = self.find(id) {
                    match &mut self.emitters[i].source {
                        Some(Generator::Animal(a)) => a.intensity = value,
                        Some(Generator::Avian(a)) => a.set_intensity(value),
                        _ => {}
                    }
                }
            }
            Command::WingPhase {
                id,
                phase,
                beats_per_second,
            } => {
                if let Some(i) = self.find(id)
                    && let Some(Generator::Avian(a)) = &mut self.emitters[i].source
                {
                    a.set_wing(phase, beats_per_second);
                }
            }
            Command::Remove { id } => {
                if let Some(i) = self.find(id) {
                    let e = &mut self.emitters[i];
                    e.removing = true;
                    e.gain_target = 0.0;
                    e.gain_step = 1.0 / (0.06 * SR);
                }
            }
            Command::Play {
                sound,
                placement,
                seed,
            } => {
                let slot = match self.shots.iter().position(|s| !s.active) {
                    Some(i) => i,
                    None => {
                        // Replace the oldest.
                        let mut oldest = 0;
                        for (i, s) in self.shots.iter().enumerate() {
                            if s.started < self.shots[oldest].started {
                                oldest = i;
                            }
                        }
                        oldest
                    }
                };
                let s = &mut self.shots[slot];
                s.active = true;
                s.started = self.clock;
                s.placement = placement;
                s.spatial.reset();
                s.performer = Performer::new(seed);
                s.performer.play(score(sound, seed));
            }
            Command::Ambience(a) => {
                self.ambience = a;
                self.soundscape.set(a);
                self.reverb.set(reverb_settings(a));
                self.send.target = send_level(a);
            }
            Command::Locomotion(speed) => {
                self.step_rate = if speed < 0.2 {
                    0.0
                } else {
                    (0.6 + 0.85 * speed).min(2.6)
                };
            }
            Command::RearCue(r) => self.rear = r,
            Command::Volume(bus, g) => match bus {
                Bus::Master => self.master.target = g,
                Bus::Ambience => self.amb_gain.target = g,
                Bus::Effects => self.fx_gain.target = g,
            },
        }
    }

    /// Renders interleaved stereo into `out` (overwriting) and updates the
    /// voice counts, peak and limiter readings in `shared`.
    pub fn render(&mut self, out: &mut [f32], shared: &Shared) {
        let frames = out.len() / 2;
        let mut done = 0;
        let mut peak = 0f32;
        let mut min_gain = 1f32;
        while done < frames {
            let n = (frames - done).min(SUB_BLOCK);
            let (p, g) = self.render_block(&mut out[done * 2..(done + n) * 2], n);
            peak = peak.max(p);
            min_gain = min_gain.min(g);
            done += n;
        }
        shared.note_peak(peak);
        if min_gain < 1.0 {
            shared.note_limiter(-gain_to_db(min_gain));
        }
        let emitters = self.emitters.iter().filter(|e| e.alive).count() as u32;
        let shots = self.shots.iter().filter(|s| s.active).count() as u32;
        shared.active_emitters.store(emitters, Ordering::Relaxed);
        shared.active_voices.store(
            emitters + shots + u32::from(self.steps.busy()) + self.soundscape.layers(),
            Ordering::Relaxed,
        );
    }

    fn render_block(&mut self, out: &mut [f32], n: usize) -> (f32, f32) {
        let mut fx_l = [0f32; SUB_BLOCK];
        let mut fx_r = [0f32; SUB_BLOCK];
        let mut fx_send = [0f32; SUB_BLOCK];
        let mut amb_l = [0f32; SUB_BLOCK];
        let mut amb_r = [0f32; SUB_BLOCK];
        let mut amb_send = [0f32; SUB_BLOCK];
        let mut mono = [0f32; SUB_BLOCK];
        let (fx_l, fx_r, fx_send) = (&mut fx_l[..n], &mut fx_r[..n], &mut fx_send[..n]);
        let (amb_l, amb_r, amb_send) = (&mut amb_l[..n], &mut amb_r[..n], &mut amb_send[..n]);
        let mono = &mut mono[..n];

        let inv: Quat = self.pose.orientation.normalize().inverse();
        let head = self.pose.position;

        // Emitters.
        for i in 0..self.emitters.len() {
            if !self.emitters[i].alive {
                continue;
            }
            let e = &mut self.emitters[i];
            if let Some(g) = &mut e.source {
                g.render(mono);
            } else {
                mono.iter_mut().for_each(|x| *x = 0.0);
            }
            for x in mono.iter_mut() {
                if e.gain < e.gain_target {
                    e.gain = (e.gain + e.gain_step).min(e.gain_target);
                } else if e.gain > e.gain_target {
                    e.gain = (e.gain - e.gain_step).max(e.gain_target);
                }
                *x *= e.gain;
            }
            let rel = inv * (e.position - head);
            e.spatial.process(mono, rel, self.rear, fx_l, fx_r, fx_send);
            if e.gain == 0.0 && e.gain_target == 0.0 {
                if e.removing {
                    e.alive = false;
                    let g = e.source.take();
                    self.return_generator(g);
                } else if let Some(v) = e.pending.take() {
                    let variation = e.variation;
                    let ok = e.source.as_mut().is_some_and(|g| g.reinit(v, variation));
                    if !ok {
                        let old = self.emitters[i].source.take();
                        self.return_generator(old);
                        let new = self.take_generator(v, variation);
                        self.emitters[i].source = new;
                    }
                    let e = &mut self.emitters[i];
                    e.voice = v;
                    e.gain_target = 1.0;
                    e.gain_step = 1.0 / (0.03 * SR);
                }
            }
        }

        // One-shots.
        let rear = self.rear;
        for s in self.shots.iter_mut().filter(|s| s.active) {
            mono.iter_mut().for_each(|x| *x = 0.0);
            s.performer.render_add(mono);
            match s.placement {
                Placement::HeadLocked { pan } => {
                    let a = (pan.clamp(-1.0, 1.0) + 1.0) * FRAC_PI_4;
                    let (gr, gl) = a.sin_cos();
                    for i in 0..n {
                        fx_l[i] += mono[i] * gl;
                        fx_r[i] += mono[i] * gr;
                        fx_send[i] += mono[i] * 0.7;
                    }
                }
                Placement::At(p) => {
                    let rel = inv * (p - head);
                    s.spatial.process(mono, rel, rear, fx_l, fx_r, fx_send);
                }
            }
            if !s.performer.busy() {
                s.active = false;
            }
        }

        // Footsteps.
        if self.step_rate > 0.0 {
            self.step_phase += self.step_rate * n as f32 / SR;
            if self.step_phase >= 1.0 {
                self.step_phase -= 1.0;
                self.step_pan = -self.step_pan;
                let sc = footstep(&mut self.step_rng);
                self.steps.play(sc);
            }
        } else {
            self.step_phase = 0.9;
        }
        if self.steps.busy() {
            mono.iter_mut().for_each(|x| *x = 0.0);
            self.steps.render_add(mono);
            let a = (self.step_pan + 1.0) * FRAC_PI_4;
            let (gr, gl) = a.sin_cos();
            for i in 0..n {
                fx_l[i] += mono[i] * gl;
                fx_r[i] += mono[i] * gr;
            }
        }

        // Ambience.
        self.soundscape.render(1.0, amb_l, amb_r, amb_send);

        // Reverberation input and output.
        let mut rev_in = [0f32; SUB_BLOCK];
        let mut rev_l = [0f32; SUB_BLOCK];
        let mut rev_r = [0f32; SUB_BLOCK];
        let fx_g = self.fx_gain.advance(n);
        let amb_g = self.amb_gain.advance(n);
        let send = self.send.advance(n);
        for i in 0..n {
            rev_in[i] = fx_send[i] * send * fx_g + amb_send[i] * amb_g;
        }
        self.reverb
            .process(&rev_in[..n], &mut rev_l[..n], &mut rev_r[..n]);

        // Sum, limit, write.
        let mut peak = 0f32;
        let mut min_gain = 1f32;
        let release = 1.0 - (-1.0 / (0.15 * SR)).exp();
        let attack = 1.0 - (-1.0 / (0.001 * SR)).exp();
        for i in 0..n {
            let m = self.master.next();
            let mut l = (fx_l[i] * fx_g + amb_l[i] * amb_g + rev_l[i]) * m;
            let mut r = (fx_r[i] * fx_g + amb_r[i] * amb_g + rev_r[i]) * m;
            let level = l.abs().max(r.abs());
            let want = if level * self.limiter > LIMIT {
                LIMIT / level
            } else {
                1.0
            };
            let k = if want < self.limiter { attack } else { release };
            self.limiter += (want - self.limiter) * k;
            l *= self.limiter;
            r *= self.limiter;
            min_gain = min_gain.min(self.limiter);
            l = l.clamp(-0.99, 0.99);
            r = r.clamp(-0.99, 0.99);
            peak = peak.max(l.abs()).max(r.abs());
            out[2 * i] = l;
            out[2 * i + 1] = r;
        }
        self.clock += n as u64;
        (peak, min_gain)
    }
}
