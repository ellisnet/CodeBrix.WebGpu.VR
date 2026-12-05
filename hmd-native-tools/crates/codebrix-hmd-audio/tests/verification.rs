//! Numerical checks of the rendered output (offline, no sound server):
//! interaural time and level differences against the head model, front/back
//! and elevation colouring, loudness against distance, absence of clicks,
//! distinguishable voices, headroom, and that the ambience does not mask the
//! animals. Run with `--nocapture` to see the tables.

use std::f32::consts::{PI, TAU};

use glam::{Quat, Vec3};
use codebrix_hmd_audio::analysis::{
    Features, band_level_db, features, interaural_lag, interaural_lag_band, max_second_difference,
    peak, rms, split_stereo,
};
use codebrix_hmd_audio::spatial::{
    HEAD_RADIUS_M, SPEED_OF_SOUND, distance_gain, rear_weight, shadow_alpha, woodworth_itd,
};
use codebrix_hmd_audio::{
    Ambience, AudioEngine, ListenerPose, OfflineRenderer, OneShot, OutputConfig, Placement,
    RearCue, Species, Variation, Voice,
};

const SR: f32 = 48_000.0;

fn offline() -> (AudioEngine, OfflineRenderer) {
    AudioEngine::offline(&OutputConfig::default())
}

/// A direction in the horizontal plane: azimuth in degrees, clockwise from
/// straight ahead (90 = right).
fn dir(azimuth_deg: f32, elevation_deg: f32) -> Vec3 {
    let (a, e) = (azimuth_deg.to_radians(), elevation_deg.to_radians());
    Vec3::new(a.sin() * e.cos(), e.sin(), -a.cos() * e.cos())
}

fn render_noise_at(pos: Vec3, seconds: f32) -> (Vec<f32>, Vec<f32>) {
    let (e, mut r) = offline();
    e.create_emitter(Voice::TestNoise, pos, Variation::NONE);
    let s = r.render_frames((seconds * SR) as usize);
    let (l, rr) = split_stereo(&s);
    let skip = (0.2 * SR) as usize;
    (l[skip..].to_vec(), rr[skip..].to_vec())
}

/// Magnitude in dB of Brown and Duda's head-shadow filter at `f` hertz.
fn shadow_db(alpha: f32, f: f32) -> f32 {
    let w0 = SPEED_OF_SOUND / HEAD_RADIUS_M;
    let w = TAU * f;
    let num = (4.0 * w0 * w0 + alpha * alpha * w * w).sqrt();
    let den = (4.0 * w0 * w0 + w * w).sqrt();
    20.0 * (num / den).log10()
}

#[test]
fn interaural_time_and_level_differences_follow_the_head_model() {
    // High frequencies: the delay is Woodworth's formula exactly. Low
    // frequencies: the head-shadow filters add group delay (more for the
    // far ear), so the low-frequency ITD is larger, between Woodworth's
    // value and Kuhn's low-frequency limit 3 (a / c) sin(azimuth) (G. F.
    // Kuhn, "Model for the interaural time differences in the azimuthal
    // plane", JASA 62(1), 1977), as with a real head.
    println!(
        "azimuth | ITD 4-12 kHz / Woodworth | ITD 0.1-0.8 kHz / Kuhn LF | broadband | ILD <500 Hz | ILD 5-9 kHz measured / model (samples, dB)"
    );
    let mut last_hf = -1.0;
    let mut worst_hf = 0f32;
    for az in [0.0f32, 30.0, 60.0, 90.0, 120.0, 150.0, 180.0, -45.0, -90.0] {
        let (l, r) = render_noise_at(dir(az, 0.0) * 2.0, 2.0);
        let lag_hf = interaural_lag_band(&l, &r, 4_000.0, 12_000.0, 48);
        let lag_lf = interaural_lag_band(&l, &r, 100.0, 800.0, 48);
        let lag = interaural_lag(&l, &r, 48);
        let psi = (az.to_radians().sin()).asin();
        let model = woodworth_itd(psi) * SR;
        let kuhn = 3.0 * HEAD_RADIUS_M / SPEED_OF_SOUND * az.to_radians().sin() * SR;
        // Model: shadow filters at 7 kHz plus the per-ear distance law.
        let u = dir(az, 0.0);
        let alpha_r = shadow_alpha(u.x.clamp(-1.0, 1.0).acos());
        let alpha_l = shadow_alpha((-u.x).clamp(-1.0, 1.0).acos());
        let p = u * 2.0;
        let ear = Vec3::new(HEAD_RADIUS_M, 0.0, 0.0);
        let dist_db =
            20.0 * (distance_gain((p - ear).length()) / distance_gain((p + ear).length())).log10();
        let model_hf = shadow_db(alpha_r, 7_000.0) - shadow_db(alpha_l, 7_000.0) + dist_db;
        let ild_low = band_level_db(&r, 80.0, 500.0) - band_level_db(&l, 80.0, 500.0);
        let ild_high = band_level_db(&r, 5_000.0, 9_000.0) - band_level_db(&l, 5_000.0, 9_000.0);
        println!(
            "{az:7.0} | {lag_hf:6.2} / {model:6.2} | {lag_lf:6.2} / {kuhn:6.2} | {lag:6.2} | {ild_low:5.2} | {ild_high:6.2} / {model_hf:6.2}"
        );
        worst_hf = worst_hf.max((lag_hf - model).abs());
        // The model's low-frequency ITD may exceed Kuhn's limit a little
        // (at 90 degrees: Woodworth's 0.66 ms plus the shadow filters'
        // own low-frequency delay give about 0.82 ms, against Kuhn's
        // 0.77 ms); allowed up to 10 % above it.
        let (lo, hi) = if model >= 0.0 {
            (model - 1.0, 1.1 * kuhn + 1.0)
        } else {
            (1.1 * kuhn - 1.0, model + 1.0)
        };
        assert!(
            lag_lf >= lo && lag_lf <= hi,
            "LF ITD at {az}: {lag_lf} outside {lo}..{hi}"
        );
        assert!(ild_low.abs() < 3.0, "low-frequency ILD at {az}: {ild_low}");
        assert!(
            (ild_high - model_hf).abs() < 3.0,
            "HF ILD at {az}: {ild_high} vs {model_hf}"
        );
        // Grows up to 60 degrees; at 90 the far ear is at the "bright spot"
        // of the sphere (shadow parameter 0.28 at 180 degrees, against 0.1
        // at 150), so the difference is smaller there, as on a real head.
        if (0.0..=60.0).contains(&az) {
            assert!(ild_high > last_hf, "HF ILD must grow towards the side");
            last_hf = ild_high;
        }
    }
    println!("largest deviation of the 4-12 kHz ITD from Woodworth: {worst_hf:.2} samples");
    assert!(worst_hf < 1.5);
    // At the side: 0.66 ms at high frequencies and a strong level
    // difference.
    let (l, r) = render_noise_at(dir(90.0, 0.0) * 2.0, 2.0);
    assert!(
        (interaural_lag_band(&l, &r, 4_000.0, 12_000.0, 48) / SR * 1000.0 - 0.656).abs() < 0.03
    );
    assert!(band_level_db(&r, 5_000.0, 9_000.0) - band_level_db(&l, 5_000.0, 9_000.0) > 12.0);
}

/// Left and right ears of test noise at `pos`, with the rear cue `rear`.
fn render_noise_with(rear: RearCue, pos: Vec3, seconds: f32) -> (Vec<f32>, Vec<f32>) {
    let (e, mut r) = AudioEngine::offline(&OutputConfig {
        rear_cue: rear,
        ..OutputConfig::default()
    });
    e.create_emitter(Voice::TestNoise, pos, Variation::NONE);
    let s = r.render_frames((seconds * SR) as usize);
    split_stereo(&s[(0.2 * SR) as usize * 2..])
}

/// Level in dB of the energy reaching both ears together, in a band
/// (adding the ears' energies, not their signals, which would comb-filter
/// through the interaural delay).
fn ears_band_db(x: &(Vec<f32>, Vec<f32>), lo: f32, hi: f32) -> f32 {
    let p = |v: &[f32]| 10f32.powf(band_level_db(v, lo, hi) / 10.0);
    10.0 * (p(&x.0) + p(&x.1)).log10()
}

/// Broadband level in dB of the energy reaching both ears.
fn ears_db(x: &(Vec<f32>, Vec<f32>)) -> f32 {
    10.0 * (rms(&x.0).powi(2) + rms(&x.1).powi(2)).log10()
}

#[test]
fn sources_behind_are_duller_and_quieter() {
    // Pairs mirrored front/back at the same lateral angle (so ITD and ILD
    // are the same): back minus front, with the default rear cue and with
    // it switched off.
    println!(
        "azimuth front/back | rear weight | 5-12 kHz (dB) default / off | broadband (dB) default / off | 0.9-1.4 kHz default"
    );
    let mut last = (0.0f32, 0.0f32);
    for az in [80.0f32, 60.0, 30.0, 0.0] {
        let measure = |rear: RearCue| {
            let f = render_noise_with(rear, dir(az, 0.0) * 2.0, 2.0);
            let b = render_noise_with(rear, dir(180.0 - az, 0.0) * 2.0, 2.0);
            (
                ears_band_db(&b, 5_000.0, 12_000.0) - ears_band_db(&f, 5_000.0, 12_000.0),
                ears_db(&b) - ears_db(&f),
                ears_band_db(&b, 900.0, 1_400.0) - ears_band_db(&f, 900.0, 1_400.0),
            )
        };
        let (hf, bb, mid) = measure(RearCue::DEFAULT);
        let (hf0, bb0, _) = measure(RearCue::OFF);
        let w = rear_weight((180.0 - az).to_radians().cos());
        println!(
            "{az:3.0} / {:3.0} | {w:.2} | {hf:+6.1} / {hf0:+5.1} | {bb:+5.1} / {bb0:+5.1} | {mid:+.1}",
            180.0 - az
        );
        // The cue grows steadily towards straight behind ...
        assert!(hf <= last.0 + 0.1 && bb <= last.1 + 0.1);
        last = (hf, bb);
        // ... and it is what makes the difference.
        assert!(hf - hf0 < -0.8 * RearCue::DEFAULT.high_cut_db * w + 0.3);
    }
    // Straight behind: clearly duller and a little quieter.
    assert!(last.0 < -9.0, "{last:?}");
    assert!(last.1 < -3.0 && last.1 > -6.0, "{last:?}");

    let up = render_noise_with(RearCue::DEFAULT, dir(0.0, 60.0) * 2.0, 2.0);
    let level = render_noise_with(RearCue::DEFAULT, dir(0.0, 0.0) * 2.0, 2.0);
    let lift = ears_band_db(&up, 6_500.0, 8_500.0) - ears_band_db(&level, 6_500.0, 8_500.0);
    println!("60 degrees up vs level, 6.5-8.5 kHz: {lift:+.1} dB");
    assert!(lift > 1.5);
}

#[test]
fn the_rear_cue_changes_smoothly_around_the_circle() {
    // A source at 2 m every 5 degrees around the head, with the default rear
    // cue and with it off; the difference is what the cue does. It must fall
    // as a smooth slope from the sides to the back: no jump between
    // neighbours and no kink (a large second difference), in particular at
    // the sides where it begins, and nothing at all in front.
    let cue: Vec<(f32, f32)> = (0..=72)
        .map(|k| {
            let p = dir(k as f32 * 5.0, 0.0) * 2.0;
            let on = render_noise_with(RearCue::DEFAULT, p, 1.2);
            let off = render_noise_with(RearCue::OFF, p, 1.2);
            (
                ears_db(&on) - ears_db(&off),
                ears_band_db(&on, 5_000.0, 12_000.0) - ears_band_db(&off, 5_000.0, 12_000.0),
            )
        })
        .collect();
    let (mut step, mut kink) = ((0f32, 0f32), (0f32, 0f32));
    for k in 1..cue.len() {
        step.0 = step.0.max((cue[k].0 - cue[k - 1].0).abs());
        step.1 = step.1.max((cue[k].1 - cue[k - 1].1).abs());
        if k + 1 < cue.len() {
            kink.0 = kink
                .0
                .max((cue[k + 1].0 - 2.0 * cue[k].0 + cue[k - 1].0).abs());
            kink.1 = kink
                .1
                .max((cue[k + 1].1 - 2.0 * cue[k].1 + cue[k - 1].1).abs());
        }
    }
    println!("degrees | rear cue: both ears dB | 5-12 kHz dB");
    for k in (0..=36).step_by(2) {
        println!("{:7} | {:+6.2} | {:+6.2}", k * 5, cue[k].0, cue[k].1);
    }
    println!(
        "largest change between 5-degree neighbours: {:.2} dB broadband, {:.2} dB at 5-12 kHz",
        step.0, step.1
    );
    println!(
        "largest second difference: {:.2} dB broadband, {:.2} dB at 5-12 kHz",
        kink.0, kink.1
    );
    // Nothing in the front half (0..90 and 270..360 degrees).
    for k in (0..=18).chain(54..=72) {
        assert!(
            cue[k].0.abs() < 0.05 && cue[k].1.abs() < 0.1,
            "{}: {:?}",
            k * 5,
            cue[k]
        );
    }
    assert!(step.0 < 0.5 && step.1 < 1.5);
    assert!(kink.0 < 0.25 && kink.1 < 0.4);
}

#[test]
fn loudness_rises_steadily_as_an_animal_approaches() {
    // The same fox (same seed: identical calls) at different distances
    // straight ahead.
    let distances = [
        40.0f32, 35.0, 30.0, 25.0, 20.0, 15.0, 12.0, 10.0, 8.0, 6.0, 4.0, 3.0, 2.0, 1.0,
    ];
    let mut levels = Vec::new();
    for &d in &distances {
        let (e, mut r) = offline();
        e.create_emitter(
            Voice::Animal(Species::Fox),
            Vec3::new(0.0, 0.0, -d),
            Variation::NONE,
        );
        let s = r.render_frames((12.0 * SR) as usize);
        levels.push(20.0 * rms(&s).log10());
    }
    println!("distance (m) -> RMS (dB) of 12 s of fox calls");
    for (d, l) in distances.iter().zip(&levels) {
        println!("{d:5.0} {l:7.1}");
    }
    for w in levels.windows(2) {
        assert!(w[1] > w[0] + 0.3, "not monotonic: {levels:?}");
    }
    let at = |d: f32| levels[distances.iter().position(|&x| x == d).unwrap()];
    println!(
        "15 m -> 1 m: {:+.1} dB; 40 m vs 1 m: {:+.1} dB",
        at(1.0) - at(15.0),
        at(40.0) - at(1.0)
    );
    assert!(at(1.0) - at(15.0) > 20.0);
    assert!(at(40.0) - at(1.0) > -32.0);

    // The same approach from straight behind (with the rear cue): still
    // steadily louder, a few dB below the front.
    let mut behind = Vec::new();
    for &d in &[40.0f32, 30.0, 20.0, 15.0, 10.0, 6.0, 3.0, 1.0] {
        let (e, mut r) = offline();
        e.create_emitter(
            Voice::Animal(Species::Fox),
            Vec3::new(0.0, 0.0, d),
            Variation::NONE,
        );
        let s = r.render_frames((12.0 * SR) as usize);
        behind.push((d, 20.0 * rms(&s).log10()));
    }
    println!(
        "behind: {}",
        behind
            .iter()
            .map(|(d, l)| format!("{d:.0} m {l:.1} dB"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    for w in behind.windows(2) {
        assert!(w[1].1 > w[0].1 + 0.3, "not monotonic behind: {behind:?}");
    }
    assert!((behind[7].1 - at(1.0)).abs() < 6.0);
}

/// Plays a 1 kHz tone at a point while `pose(t)` moves the head, rendering
/// in 90 Hz steps like an application rendering at the headset's 90 Hz;
/// returns (left, right).
fn tone_under_motion(
    pos: Vec3,
    seconds: f32,
    pose: impl Fn(f32) -> ListenerPose,
) -> (Vec<f32>, Vec<f32>) {
    let (e, mut r) = offline();
    e.set_listener_pose(pose(0.0));
    e.play(
        OneShot::TestTone {
            frequency_hz: 1000.0,
            seconds: seconds + 0.5,
        },
        Placement::At(pos),
    );
    let mut out = Vec::new();
    let ticks = (seconds * 90.0) as usize;
    for k in 0..ticks {
        e.set_listener_pose(pose(k as f32 / 90.0));
        let n =
            ((k + 1) as f32 * SR / 90.0).round() as usize - (k as f32 * SR / 90.0).round() as usize;
        let start = out.len();
        out.resize(start + n * 2, 0.0);
        r.render(&mut out[start..]);
    }
    let (l, rr) = split_stereo(&out);
    let skip = (0.25 * SR) as usize;
    (l[skip..].to_vec(), rr[skip..].to_vec())
}

#[test]
fn fast_head_turns_and_jumps_do_not_click() {
    // A smooth 1 kHz sine of peak A has a second difference of at most
    // A (2 pi f / fs)^2; a click (a step or a kink) exceeds it.
    let bound = |x: &[f32]| peak(x) * (TAU * 1000.0 / SR).powi(2);
    type PoseFn = Box<dyn Fn(f32) -> ListenerPose>;
    let cases: [(&str, PoseFn); 3] = [
        ("still head", Box::new(|_| ListenerPose::IDENTITY)),
        (
            "turning at 720 degrees per second",
            Box::new(|t| ListenerPose::new(Vec3::ZERO, Quat::from_rotation_y(4.0 * PI * t))),
        ),
        (
            "jumping 5 m sideways every 0.5 s",
            Box::new(|t| {
                let side = if (t * 2.0) as i32 % 2 == 0 { 0.0 } else { 5.0 };
                ListenerPose::new(Vec3::new(side, 0.0, 0.0), Quat::IDENTITY)
            }),
        ),
    ];
    for (name, pose) in cases {
        let (l, r) = tone_under_motion(Vec3::new(1.0, 0.0, -2.0), 2.0, pose);
        let (sl, sr) = (max_second_difference(&l), max_second_difference(&r));
        let (bl, br) = (bound(&l), bound(&r));
        println!(
            "{name}: max second difference / smooth bound: left {:.3}, right {:.3}",
            sl / bl,
            sr / br
        );
        assert!(sl < bl * 1.25 && sr < br * 1.25, "{name}: click");
    }
}

fn render_species(sp: Species, held: bool, seconds: f32, seed: u64) -> Vec<f32> {
    let (e, mut r) = offline();
    let v = if held {
        Voice::AnimalHeld(sp)
    } else {
        Voice::Animal(sp)
    };
    e.create_emitter(
        v,
        Vec3::new(0.0, 0.0, -1.0),
        Variation {
            seed,
            ..Variation::NONE
        },
    );
    let s = r.render_frames((seconds * SR) as usize);
    split_stereo(&s).0
}

fn loudest_frame_db(x: &[f32]) -> f32 {
    20.0 * x.chunks(480).map(rms).fold(0.0, f32::max).log10()
}

#[test]
fn the_species_are_distinguishable() {
    let mut feats: Vec<(Species, Features)> = Vec::new();
    println!(
        "species | centroid Hz | spread Hz | 85% rolloff Hz | flatness | modulation Hz | onsets/s | loudest 10 ms (dB at 1 m)"
    );
    for sp in Species::ALL {
        // Two individuals, 30 s each, so the numbers are not one call's.
        let mut x = render_species(sp, false, 30.0, 1);
        x.extend(render_species(sp, false, 30.0, 2));
        let f = features(&x);
        println!(
            "{:8} | {:6.0} | {:6.0} | {:6.0} | {:.3} | {:5.1} | {:.2} | {:.1}",
            sp.name(),
            f.centroid_hz,
            f.spread_hz,
            f.rolloff_hz,
            f.flatness,
            f.modulation_hz,
            f.onsets_per_s,
            loudest_frame_db(&x)
        );
        feats.push((sp, f));
    }
    // Pairwise separation: spectral position (in octaves of the centroid),
    // rhythm (octaves of the modulation rate) and noisiness.
    for i in 0..feats.len() {
        for j in i + 1..feats.len() {
            let (a, b) = (&feats[i].1, &feats[j].1);
            let spectral = (a.centroid_hz / b.centroid_hz).log2().abs() / 0.25;
            let rhythm = (a.modulation_hz / b.modulation_hz).log2().abs() / 0.5;
            let noise = (a.flatness - b.flatness).abs() / 0.1;
            let d = spectral.max(rhythm).max(noise);
            println!(
                "{:8} vs {:8}: centroid {:.2} oct, rhythm {:.2} oct, flatness {:.2} -> separation {:.1}",
                feats[i].0.name(),
                feats[j].0.name(),
                (a.centroid_hz / b.centroid_hz).log2().abs(),
                (a.modulation_hz / b.modulation_hz).log2().abs(),
                (a.flatness - b.flatness).abs(),
                d
            );
            assert!(d >= 1.0, "{} and {} are too alike", feats[i].0, feats[j].0);
        }
    }
    // Size: the deer is the lowest voice, the bunny the highest.
    let c = |s: Species| feats.iter().find(|f| f.0 == s).unwrap().1.centroid_hz;
    for sp in Species::ALL {
        assert!(c(Species::Deer) <= c(sp) && c(Species::Bunny) >= c(sp));
    }
}

#[test]
fn held_animals_are_softer_and_darker() {
    for sp in Species::ALL {
        let calling = render_species(sp, false, 30.0, 3);
        let held = render_species(sp, true, 30.0, 3);
        let (lc, lh) = (loudest_frame_db(&calling), loudest_frame_db(&held));
        let (fc, fh) = (features(&calling), features(&held));
        println!(
            "{:8}: loudest {:.1} -> {:.1} dB, centroid {:.0} -> {:.0} Hz, onsets/s {:.2} -> {:.2}",
            sp.name(),
            lc,
            lh,
            fc.centroid_hz,
            fh.centroid_hz,
            fc.onsets_per_s,
            fh.onsets_per_s
        );
        assert!(lh < lc - 3.0, "{sp}: held is not softer");
        assert!(fh.centroid_hz < fc.centroid_hz, "{sp}: held is not darker");
    }
}

#[test]
fn individuals_of_a_species_differ_a_little() {
    let a = features(&render_species(Species::Fox, false, 20.0, 1));
    let (e, mut r) = offline();
    e.create_emitter(
        Voice::Animal(Species::Fox),
        Vec3::new(0.0, 0.0, -1.0),
        Variation::from_seed(2),
    );
    let b = features(&split_stereo(&r.render_frames(20 * 48_000)).0);
    println!(
        "two foxes: centroid {:.0} / {:.0} Hz",
        a.centroid_hz, b.centroid_hz
    );
    assert!((a.centroid_hz / b.centroid_hz).log2().abs() < 0.25);
    assert!(a != b);
}

#[test]
fn ambience_never_masks_a_distant_animal() {
    let (e, mut r) = offline();
    e.set_ambience(Ambience::Forest);
    let forest = r.render_frames((30.0 * SR) as usize);
    let (fl, _) = split_stereo(&forest[(6.0 * SR) as usize * 2..]);
    println!(
        "species at 35 m vs forest ambience, level in the animal's main band (centroid +-1 octave), active frames"
    );
    let mut worst = f32::INFINITY;
    for sp in Species::ALL {
        let x = render_species(sp, false, 30.0, 4);
        let c = features(&x).centroid_hz;
        let (lo, hi) = (c / 2.0, c * 2.0);
        // At 35 m the distance law lowers the 1 m level by:
        let att = 20.0 * distance_gain(35.0).log10();
        let amb = band_level_db(&fl, lo, hi);
        // In front, and straight behind (with the default rear cue).
        let (e, mut r) = offline();
        e.create_emitter(
            Voice::Animal(sp),
            Vec3::new(0.0, 0.0, 1.0),
            Variation {
                seed: 4,
                ..Variation::NONE
            },
        );
        let behind = split_stereo(&r.render_frames((30.0 * SR) as usize)).0;
        for (where_, sig) in [("in front", &x), ("behind", &behind)] {
            let animal = band_level_db(sig, lo, hi) + att;
            println!(
                "{:8} {where_:8}: {:.0}-{:.0} Hz: animal {animal:.1} dB, ambience {amb:.1} dB -> {:+.1} dB",
                sp.name(),
                lo,
                hi,
                animal - amb
            );
            worst = worst.min(animal - amb);
        }
    }
    assert!(worst > 3.0, "an animal is masked at 35 m");
}

#[test]
fn a_busy_game_scene_has_headroom_and_a_crowded_one_does_not_clip() {
    // Typical: animals 3-30 m away, the Avian overhead, forest, interface
    // sounds.
    let (e, mut r) = offline();
    e.set_ambience(Ambience::Forest);
    for (i, sp) in Species::ALL.iter().enumerate() {
        let a = i as f32 * 1.3;
        let d = 3.0 + 6.0 * i as f32;
        e.create_emitter(
            Voice::Animal(*sp),
            Vec3::new(d * a.sin(), 0.0, -d * a.cos()),
            Variation::from_seed(i as u64),
        );
    }
    let avian = e.create_emitter(Voice::Avian, Vec3::new(0.0, 6.0, -3.0), Variation::NONE);
    e.set_locomotion_speed(1.4);
    let mut out = r.render_frames((5.0 * SR) as usize);
    e.play(OneShot::PickUp, Placement::CENTRE);
    out.extend(r.render_frames((2.0 * SR) as usize));
    e.set_emitter_position(avian, Vec3::new(0.0, 0.0, -1.2));
    e.set_emitter_intensity(avian, 1.0);
    e.play(OneShot::HandOver, Placement::CENTRE);
    out.extend(r.render_frames((3.0 * SR) as usize));
    e.play(OneShot::Points(50), Placement::CENTRE);
    out.extend(r.render_frames((2.0 * SR) as usize));
    e.play(OneShot::Win, Placement::CENTRE);
    e.set_ambience(Ambience::Temple);
    out.extend(r.render_frames((8.0 * SR) as usize));
    let s = e.stats();
    println!(
        "typical scene: peak {:.3} ({:.1} dBFS), limiter {:.2} dB",
        peak(&out),
        20.0 * peak(&out).log10(),
        s.limiter_db
    );
    assert!(peak(&out) < 0.7);
    assert_eq!(s.limiter_db, 0.0);

    // Crowded worst case: every animal 1 m away and everything at once.
    let (e, mut r) = offline();
    e.set_ambience(Ambience::Temple);
    for i in 0..15 {
        let sp = Species::ALL[i % 5];
        let a = i as f32 * 0.4;
        e.create_emitter(
            Voice::Animal(sp),
            Vec3::new(a.sin(), 0.0, -a.cos()),
            Variation::from_seed(i as u64),
        );
    }
    let av = e.create_emitter(Voice::Avian, Vec3::new(0.0, 0.0, -1.0), Variation::NONE);
    e.set_emitter_intensity(av, 1.0);
    e.play(OneShot::Win, Placement::CENTRE);
    e.play(OneShot::Points(100), Placement::CENTRE);
    let out = r.render_frames((10.0 * SR) as usize);
    let s = e.stats();
    println!(
        "crowded scene: peak {:.3}, limiter up to {:.2} dB",
        peak(&out),
        s.limiter_db
    );
    assert!(peak(&out) <= 0.99);
    assert!(s.limiter_db < 6.0);
}

#[test]
fn the_avian_comes_through_and_grows_when_she_hovers_in_front() {
    let render = |intensity: f32| {
        let (e, mut r) = offline();
        let id = e.create_emitter(Voice::Avian, Vec3::new(0.0, 0.0, -1.5), Variation::NONE);
        e.set_emitter_intensity(id, intensity);
        let s = r.render_frames((6.0 * SR) as usize);
        split_stereo(&s[(2.0 * SR) as usize * 2..]).0
    };
    let calm = render(0.3);
    let near = render(1.0);
    let shimmer = |x: &[f32]| band_level_db(x, 1_200.0, 4_500.0);
    let warm = |x: &[f32]| band_level_db(x, 600.0, 1_050.0);
    println!(
        "Avian shimmer band {:+.1} dB, warm band {:+.1} dB at intensity 1 vs 0.3",
        shimmer(&near) - shimmer(&calm),
        warm(&near) - warm(&calm)
    );
    assert!(shimmer(&near) - shimmer(&calm) > 3.0);
}

#[test]
fn emitters_come_and_go_without_leaks() {
    let (e, mut r) = offline();
    let mut ids = Vec::new();
    for round in 0..10 {
        for i in 0..30 {
            let v = if i % 7 == 0 {
                Voice::Avian
            } else {
                Voice::Animal(Species::ALL[i % 5])
            };
            ids.push(e.create_emitter(
                v,
                Vec3::new(i as f32, 0.0, -5.0),
                Variation::from_seed(i as u64),
            ));
        }
        r.render_frames(4800);
        for (k, id) in ids.iter().enumerate() {
            if k % 3 == 0 {
                e.set_emitter_voice(*id, Voice::AnimalHeld(Species::Deer));
            }
        }
        r.render_frames(4800);
        for id in ids.drain(..) {
            e.remove_emitter(id);
        }
        r.render_frames(9600);
        assert_eq!(e.stats().active_emitters, 0, "round {round}");
    }
    assert_eq!(e.stats().dropped_commands, 0);
}
