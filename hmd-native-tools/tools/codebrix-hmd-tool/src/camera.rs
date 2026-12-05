//! The `camera` subcommand: capture from the head-tracking cameras while the
//! motion sensor streams, report rates, timing and brightness, and save
//! sample frames as PNG files.
//!
//! It is the first look at the cameras of a headset of this family: it proves that the
//! cameras' video node opens (the udev rules, the `uvcvideo` driver, the USB bandwidth),
//! that the exposure-and-gain command reaches the sensors, and how the frames' times
//! relate to the motion sensor's clock. The device facts it relies on are documented in
//! `codebrix_hmd_wmr::camera`: on the Samsung HMD Odyssey (2017) one 1280 x 481 grey
//! frame holds both cameras' 640 x 480 images side by side (HT0 left, HT1 right) below
//! one metadata row; at 90 frames per second the device interleaves one room-tracking
//! frame with two controller-tracking frames in a 33.3 ms cycle; the frames carry no
//! device time and are stamped on arrival. Those values come from the profile's
//! `cameras` section, so another model of the family changes them there.
//!
//! What to do while it runs (default 3 s): nothing. Put the headset where its cameras see
//! a lit room; the default room exposure (6000 us, gain 127) then gives a visible picture.
//! The command does not drive the controllers, so their rings show only their own idle
//! behaviour (dim while moved, off when still); the controller frames stay black at
//! their power-up setting (0 us on the Odyssey) unless `--controller-exposure` gives them
//! one.
//!
//! What it prints, in order, and how to read it:
//!
//! * per head-tracking camera, the share of pixels inside the calibration's metric radius
//!   and how far off axis the image centre and corner look, then the stereo pair's
//!   baseline and rotation: a check that the calibration was read and makes sense (the
//!   development Odyssey's stored calibration, in codebrix-hmd-wmr's test fixtures,
//!   gives a baseline of 0.121 m and viewing directions 47.4 degrees apart);
//! * the motion sensor's `video_timestamp` marks with the cameras OFF for 1 s, and again
//!   while they run: on the Odyssey both come at about 48 Hz. That they occur without
//!   the cameras, and (last line) that the frames' exposure midpoints fall after them
//!   with a spread close to that of a uniform spread over the mark period, is the
//!   OBSERVED finding that these marks are no frame clock on this model;
//! * the frame counts: "lost" counts gaps in the frame counter (device or USB), "dropped"
//!   frames the queue had no room for, "corrupt" frames whose metadata did not decode. A
//!   good run has all three at or near 0;
//! * per camera and frame kind: the rate (at 90 frames per second 30 room and 60
//!   controller frames a second per camera; at 30, 30 room frames and no controller
//!   frames), the mean brightness (near 0 means black: covered lenses, a dark room, or
//!   controller frames at 0 us), the exposure and gain the metadata row reports (these
//!   should match what was set, a few frames after the start), the arrival intervals on
//!   the host clock and the estimated lead of the exposure midpoint over the arrival;
//! * the clock estimate: the host clock's drift against the motion sensor's in ppm (a
//!   rough figure on a 3 s run), and the exposure midpoints' spacing on the sensor clock
//!   against the nominal frame period.
//!
//! A bad result: "no camera frames for 2 s" (the stream started but nothing arrived: try
//! again with the headset re-plugged, check that nothing else holds the video node);
//! an error opening the video node (the udev rules, see setup/); rates well below the
//! nominal (a USB port that cannot carry the stream).
//!
//! The saved PNGs (`captures/camera-UNIXTIME/LOCATION-KIND-NN-seqSEQUENCE.png`) are the
//! raw images of each camera, uncorrected.

use std::collections::BTreeMap;
use std::fs;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use codebrix_hmd_core::glam::Vec2;
use codebrix_hmd_core::{
    CameraFrame, CameraFrameKind, ClockEstimator, Headset, HeadsetCalibration, HeadsetEvent,
    HmdError, HmdResult,
};
use codebrix_hmd_wmr::WmrHeadset;
use codebrix_hmd_wmr::camera::{
    CameraModel, CaptureSettings, CaptureStats, DEFAULT_EXPOSURE_US, DEFAULT_GAIN, FrameRate, MAX_EXPOSURE_US,
    MIN_EXPOSURE_US, MIN_GAIN, WmrCameras,
};

use crate::png;

/// Options of the `camera` subcommand.
#[derive(Debug, Clone, PartialEq)]
pub struct CameraOptions {
    seconds: f64,
    save: usize,
    exposure_us: u16,
    gain: u8,
    frame_rate: FrameRate,
    /// `None`: the model's power-up setting (its profile's).
    controller_exposure_us: Option<u16>,
    /// `None`: the model's power-up setting (its profile's).
    controller_gain: Option<u8>,
}

impl CameraOptions {
    /// Parses `[--seconds N] [--save K] [--exposure E] [--gain G] [--fps 30|90]
    /// [--controller-exposure US] [--controller-gain G]`.
    pub fn parse(args: &[&str]) -> Result<Self, String> {
        let mut options = CameraOptions {
            seconds: 3.0,
            save: 2,
            exposure_us: DEFAULT_EXPOSURE_US,
            gain: DEFAULT_GAIN,
            frame_rate: FrameRate::Hz90,
            controller_exposure_us: None,
            controller_gain: None,
        };
        let mut rest = args.iter();
        while let Some(&flag) = rest.next() {
            let value = rest
                .next()
                .ok_or_else(|| format!("{flag} needs a value"))?;
            let bad = || format!("bad value for {flag}: {value}");
            match flag {
                "--seconds" => {
                    options.seconds = value.parse().map_err(|_| bad())?;
                    if !(options.seconds > 0.0 && options.seconds <= 600.0) {
                        return Err(format!("{flag} must be between 0 and 600"));
                    }
                }
                "--save" => {
                    options.save = value.parse().map_err(|_| bad())?;
                    if options.save > 100 {
                        return Err(format!("{flag} must be at most 100"));
                    }
                }
                "--exposure" => {
                    options.exposure_us = value.parse().map_err(|_| bad())?;
                    if !(MIN_EXPOSURE_US..=MAX_EXPOSURE_US).contains(&options.exposure_us) {
                        return Err(format!(
                            "{flag} must be between {MIN_EXPOSURE_US} and {MAX_EXPOSURE_US} (microseconds)"
                        ));
                    }
                }
                "--gain" => {
                    options.gain = value.parse().map_err(|_| bad())?;
                    if options.gain < MIN_GAIN {
                        return Err(format!("{flag} must be between {MIN_GAIN} and 255"));
                    }
                }
                "--controller-exposure" => {
                    let us: u16 = value.parse().map_err(|_| bad())?;
                    options.controller_exposure_us = Some(us);
                    if us > MAX_EXPOSURE_US {
                        return Err(format!(
                            "{flag} must be between 0 and {MAX_EXPOSURE_US} (microseconds)"
                        ));
                    }
                }
                "--controller-gain" => {
                    let gain: u8 = value.parse().map_err(|_| bad())?;
                    options.controller_gain = Some(gain);
                    if gain < MIN_GAIN {
                        return Err(format!("{flag} must be between {MIN_GAIN} and 255"));
                    }
                }
                "--fps" => {
                    options.frame_rate = match *value {
                        "30" => FrameRate::Hz30,
                        "90" => FrameRate::Hz90,
                        _ => return Err(format!("{flag} must be 30 or 90")),
                    }
                }
                _ => return Err(format!("unknown option {flag}")),
            }
        }
        Ok(options)
    }
}

/// Statistics of one camera and frame kind.
#[derive(Default)]
struct Series {
    arrival_ns: Vec<u64>,
    midpoint_ns: Vec<u64>,
    brightness_sum: f64,
    exposure_us: Option<(f32, f32)>,
    gain: Option<(u32, u32)>,
    saved: Vec<CameraFrame>,
}

fn widen<T: PartialOrd + Copy>(range: &mut Option<(T, T)>, value: T) {
    *range = Some(match *range {
        None => (value, value),
        Some((low, high)) => (
            if value < low { value } else { low },
            if value > high { value } else { high },
        ),
    });
}

/// Mean pixel value over every fourth pixel of every fourth row (cheap enough
/// for every frame at 90 frames per second).
fn sampled_brightness(frame: &CameraFrame) -> f64 {
    let (mut sum, mut count) = (0u64, 0u64);
    for y in (0..frame.height).step_by(4) {
        for &p in frame.row(y).iter().step_by(4) {
            sum += p as u64;
            count += 1;
        }
    }
    sum as f64 / count.max(1) as f64
}

fn kind_name(kind: CameraFrameKind) -> &'static str {
    match kind {
        CameraFrameKind::RoomTracking => "room",
        CameraFrameKind::ControllerTracking => "controller",
    }
}

/// Mean, standard deviation, minimum and maximum.
fn summary(values: &[f64]) -> Option<(f64, f64, f64, f64)> {
    if values.is_empty() {
        return None;
    }
    let n = values.len() as f64;
    let mean = values.iter().sum::<f64>() / n;
    let sd = (values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n).sqrt();
    let min = values.iter().copied().fold(f64::INFINITY, f64::min);
    let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    Some((mean, sd, min, max))
}

fn intervals_ms(times_ns: &[u64]) -> Vec<f64> {
    times_ns
        .windows(2)
        .map(|w| (w[1] as f64 - w[0] as f64) / 1e6)
        .collect()
}

/// Polls the motion sensor once, waiting at most `timeout`, which keeps the
/// headset's clock estimate and its list of `video_timestamp` marks fresh.
/// Returns the number of motion samples received.
fn pump_imu(
    headset: &mut WmrHeadset,
    events: &mut Vec<HeadsetEvent>,
    timeout: Duration,
) -> HmdResult<usize> {
    events.clear();
    headset.poll_events(timeout, events)?;
    Ok(events
        .iter()
        .filter(|e| matches!(e, HeadsetEvent::Imu(_)))
        .count())
}

/// Runs the subcommand.
pub fn run(options: &CameraOptions) -> HmdResult<()> {
    let mut headset = super::open()?;
    let calibration = headset.read_calibration()?;
    headset.start_sensors()?;
    print_geometry(&calibration);

    // Watch the motion sensor's `video_timestamp` marks with the cameras off
    // first: on the Odyssey they occur at about 48 Hz with or without the
    // cameras and have no fixed phase to the frames (see the timing section
    // of codebrix_hmd_wmr::camera). The two counts below make that visible.
    let mut events = Vec::new();
    let quiet_start = Instant::now();
    while quiet_start.elapsed() < Duration::from_secs(1) {
        pump_imu(&mut headset, &mut events, Duration::from_millis(20))?;
    }
    let (quiet_marks, _) = headset.take_video_timestamps();
    report_marks("cameras off", &quiet_marks);

    let model = CameraModel::from_profile(headset.profile())?;
    let power_up = model.controller_power_up();
    let mut cameras = WmrCameras::open(&calibration, model)?;
    let layout = cameras.layout().clone();
    println!(
        "Camera node:      {} ({}x{} combined frame; cameras: {})",
        cameras.video_node().node.display(),
        layout.width,
        layout.height,
        layout
            .cameras
            .iter()
            .map(|c| format!("{} at x {}", c.location, c.x))
            .collect::<Vec<_>>()
            .join(", ")
    );
    // The controller frames: as asked, else the model's power-up settings (left alone
    // when the model has no controller frames).
    let controller = match (options.controller_exposure_us, options.controller_gain, power_up) {
        (Some(e), Some(g), _) => Some((e, g)),
        (e, g, Some(p)) => Some((e.unwrap_or(p.exposure_us), g.unwrap_or(p.gain))),
        (Some(e), None, None) => Some((e, MIN_GAIN)),
        (None, Some(g), None) => Some((0, g)),
        (None, None, None) => None,
    };
    for region in &layout.cameras {
        cameras.set_exposure_gain(region.camera, options.exposure_us, options.gain)?;
        if let Some((e, g)) = controller {
            cameras.set_controller_exposure_gain(region.camera, e, g)?;
        }
    }
    println!(
        "Exposure {} us, gain {} on every camera (controller frames {}); {} frames per second; capturing for {} s",
        options.exposure_us,
        options.gain,
        controller.map_or("none".to_string(), |(e, g)| format!("{e} us, gain {g}")),
        options.frame_rate.per_second(),
        options.seconds
    );
    let settings = CaptureSettings {
        frame_rate: options.frame_rate,
        ..CaptureSettings::default()
    };
    let stream = cameras.start(settings)?;
    let captured = capture(&mut headset, &stream, options);
    // Stop and release on every path, then report the first error.
    let stopped = stream.stop();
    let closed = cameras.close();
    let (series, marks, imu_samples, wall) = captured?;
    let stats = stopped?;
    closed?;
    println!("Camera stream stopped, camera interface released.");

    report(
        options,
        &calibration,
        &series,
        &stats,
        headset.device_clock(),
        &marks,
        imu_samples,
        wall,
    );
    save_frames(&calibration, &series)
}

type Captured = (BTreeMap<(usize, CameraFrameKind), Series>, Vec<u64>, usize, f64);

fn capture(
    headset: &mut WmrHeadset,
    stream: &codebrix_hmd_wmr::camera::CameraStream,
    options: &CameraOptions,
) -> HmdResult<Captured> {
    let duration = Duration::from_secs_f64(options.seconds);
    let mut series: BTreeMap<(usize, CameraFrameKind), Series> = BTreeMap::new();
    let mut events = Vec::new();
    let mut marks = Vec::new();
    let mut imu_samples = 0;
    let started = Instant::now();
    let mut last_frame = Instant::now();
    let mut first_frame: Option<Instant> = None;
    while started.elapsed() < duration {
        imu_samples += pump_imu(headset, &mut events, Duration::from_millis(2))?;
        marks.extend(headset.take_video_timestamps().0);
        loop {
            match stream.frames().try_recv() {
                Ok(frames) => {
                    last_frame = Instant::now();
                    let since_start = first_frame.get_or_insert(last_frame).elapsed();
                    for frame in frames {
                        record(&mut series, frame, since_start, options);
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    return Err(HmdError::InvalidState(
                        "the capture ended early".to_string(),
                    ));
                }
            }
        }
        if last_frame.elapsed() > Duration::from_secs(2) {
            return Err(HmdError::Timeout("no camera frames for 2 s".to_string()));
        }
    }
    Ok((series, marks, imu_samples, started.elapsed().as_secs_f64()))
}

fn record(
    series: &mut BTreeMap<(usize, CameraFrameKind), Series>,
    frame: CameraFrame,
    since_first: Duration,
    options: &CameraOptions,
) {
    let entry = series.entry((frame.camera, frame.kind)).or_default();
    entry.arrival_ns.push(frame.host_arrival_ns);
    entry.midpoint_ns.push(frame.host_exposure_midpoint_ns);
    entry.brightness_sum += sampled_brightness(&frame);
    widen(&mut entry.exposure_us, frame.exposure_us);
    widen(&mut entry.gain, frame.gain);
    // Keep K frames evenly spaced over the run: the first frame after each
    // of the times (j + 0.5) * duration / K.
    let j = entry.saved.len();
    if j < options.save {
        let due = (j as f64 + 0.5) * options.seconds / options.save as f64;
        if since_first.as_secs_f64() >= due {
            entry.saved.push(frame);
        }
    }
}

fn report_marks(label: &str, marks: &[u64]) {
    let gaps: Vec<f64> = intervals_ms(marks);
    match summary(&gaps) {
        Some((mean, sd, min, max)) => println!(
            "Sensor video_timestamp marks ({label}): {} marks, every {mean:.3} ms (sd {sd:.3}, {min:.2} to {max:.2})",
            marks.len()
        ),
        None => println!(
            "Sensor video_timestamp marks ({label}): {} marks",
            marks.len()
        ),
    }
}

fn print_geometry(calibration: &HeadsetCalibration) {
    for camera in calibration
        .cameras
        .iter()
        .filter(|c| c.purpose == codebrix_hmd_core::CameraPurpose::HeadTracking)
    {
        let [w, h] = camera.sensor_size;
        let (mut covered, mut total) = (0, 0);
        for y in (0..h).step_by(8) {
            for x in (0..w).step_by(8) {
                total += 1;
                covered += camera
                    .unproject(Vec2::new(x as f32 + 0.5, y as f32 + 0.5))
                    .is_some() as u32;
            }
        }
        let centre = camera.unproject(Vec2::new(w as f32 / 2.0, h as f32 / 2.0));
        let corner = camera.unproject(Vec2::new(0.5, 0.5));
        let angle = |ray: Option<codebrix_hmd_core::glam::Vec3>| {
            ray.map_or("outside the model".to_string(), |r| {
                format!("{:.1} deg off axis", r.angle_between(codebrix_hmd_core::glam::Vec3::NEG_Z).to_degrees())
            })
        };
        println!(
            "Camera {} model: {:.1}% of pixels inside the metric radius; image centre {}, top-left corner {}",
            camera.location,
            100.0 * covered as f64 / total.max(1) as f64,
            angle(centre),
            angle(corner)
        );
    }
    if let Some(pair) = calibration.head_tracking_stereo_pair() {
        let p = pair.second_in_first.position;
        let (axis, angle) = pair.second_in_first.orientation.to_axis_angle();
        println!(
            "Stereo pair {} -> {}: baseline {:.4} m, position ({:.4}, {:.4}, {:.4}) m, rotation {:.2} deg about ({:.3}, {:.3}, {:.3}), viewing directions {:.2} deg apart",
            calibration.cameras[pair.first].location,
            calibration.cameras[pair.second].location,
            pair.baseline(),
            p.x,
            p.y,
            p.z,
            angle.to_degrees(),
            axis.x,
            axis.y,
            axis.z,
            pair.convergence_angle().to_degrees()
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn report(
    options: &CameraOptions,
    calibration: &HeadsetCalibration,
    series: &BTreeMap<(usize, CameraFrameKind), Series>,
    stats: &CaptureStats,
    clock: &ClockEstimator,
    marks: &[u64],
    imu_samples: usize,
    wall: f64,
) {
    println!("--- summary ---");
    println!(
        "Frames:           {} received, {} delivered, {} lost by the device or USB (counter gaps), {} dropped (queue full), {} corrupt",
        stats.received, stats.delivered, stats.lost, stats.dropped_queue_full, stats.corrupt
    );
    for ((camera, kind), s) in series {
        let name = &calibration.cameras[*camera].location;
        let n = s.arrival_ns.len();
        let span = match (s.arrival_ns.first(), s.arrival_ns.last()) {
            (Some(a), Some(b)) if n > 1 => (b - a) as f64 / 1e9,
            _ => 0.0,
        };
        let rate = if span > 0.0 { (n - 1) as f64 / span } else { 0.0 };
        let (exposure_low, exposure_high) = s.exposure_us.unwrap_or_default();
        let (gain_low, gain_high) = s.gain.unwrap_or_default();
        println!(
            "{name} {:10}: {n:4} frames, {rate:6.2} per second, mean brightness {:6.2}, exposure {exposure_low:.0} to {exposure_high:.0} us, gain {gain_low} to {gain_high}",
            kind_name(*kind),
            s.brightness_sum / n.max(1) as f64,
        );
        if let Some((mean, sd, min, max)) = summary(&intervals_ms(&s.arrival_ns)) {
            println!(
                "    arrival intervals (host clock): mean {mean:.3} ms, sd {sd:.3}, min {min:.3}, max {max:.3}"
            );
        }
        let lead: Vec<f64> = s
            .arrival_ns
            .iter()
            .zip(&s.midpoint_ns)
            .map(|(a, m)| (a - m) as f64 / 1e6)
            .collect();
        if let Some((mean, _, min, max)) = summary(&lead) {
            println!(
                "    estimated exposure midpoint before arrival: {mean:.3} ms ({min:.3} to {max:.3})"
            );
        }
    }

    // The clock relationship.
    println!(
        "Motion sensor:    {imu_samples} samples in {wall:.2} s; {} reports used for the clock estimate",
        clock.sample_count()
    );
    match clock.drift_ppm() {
        Some(ppm) => println!(
            "Clock estimate:   host clock runs {ppm:+.1} ppm relative to the motion sensor clock (fitted over {wall:.0} s; short runs give a rough figure)"
        ),
        None => println!("Clock estimate:   too short to measure drift"),
    }
    // All frames of the first camera, in order: arrival and estimated
    // exposure midpoint, the midpoint also on the motion sensor clock.
    let first_camera = series.keys().map(|k| k.0).min();
    let mut frame_times: Vec<(u64, u64)> = series
        .iter()
        .filter(|(k, _)| Some(k.0) == first_camera)
        .flat_map(|(_, s)| s.arrival_ns.iter().copied().zip(s.midpoint_ns.iter().copied()))
        .collect();
    frame_times.sort();
    let device: Vec<u64> = frame_times
        .iter()
        .filter_map(|&(_, midpoint)| clock.host_to_device(midpoint))
        .collect();
    if let (Some(&(arrival, midpoint)), Some(&dev)) = (frame_times.first(), device.first()) {
        println!(
            "Frame times:      first frame arrived at host {:.6} s; exposure midpoint estimated at host {:.6} s = motion sensor clock {:.6} s (host - sensor {:.6} s)",
            arrival as f64 / 1e9,
            midpoint as f64 / 1e9,
            dev as f64 / 1e9,
            (midpoint as f64 - dev as f64) / 1e9
        );
    }
    let nominal = 1000.0 / options.frame_rate.per_second() as f64;
    for ((camera, kind), s) in series.iter().filter(|(k, _)| Some(k.0) == first_camera) {
        let on_sensor: Vec<u64> = s
            .midpoint_ns
            .iter()
            .filter_map(|&t| clock.host_to_device(t))
            .collect();
        // This kind's usual spacing is the most common whole number of frame
        // periods between its frames; longer gaps (lost frames, the other
        // kind's frames in between) are left out.
        let all = intervals_ms(&on_sensor);
        let mut periods: Vec<i64> = all.iter().map(|ms| (ms / nominal).round() as i64).collect();
        periods.sort_unstable();
        let Some(&usual) = periods.get(periods.len() / 2) else {
            continue;
        };
        let expected = usual.max(1) as f64 * nominal;
        let steps: Vec<f64> = all
            .into_iter()
            .filter(|&ms| (ms / nominal).round() as i64 == usual)
            .collect();
        if let Some((mean, sd, min, max)) = summary(&steps) {
            println!(
                "    {} {} exposure midpoints on the sensor clock, frames {usual} period(s) apart: interval mean {mean:.4} ms (nominal {expected:.4}, {:+.0} ppm), sd {sd:.4}, min {min:.3}, max {max:.3} ({} intervals)",
                calibration.cameras[*camera].location,
                kind_name(*kind),
                (mean / expected - 1.0) * 1e6,
                steps.len()
            );
        }
    }
    report_marks("cameras on", marks);
    // Phase of each frame's exposure midpoint after the preceding mark.
    let phases: Vec<f64> = device
        .iter()
        .filter_map(|&d| {
            let i = marks.partition_point(|&m| m <= d);
            (i > 0).then(|| (d - marks[i - 1]) as f64 / 1e6)
        })
        .collect();
    if let Some((mean, sd, min, max)) = summary(&phases) {
        println!(
            "    exposure midpoint after the preceding mark: mean {mean:.2} ms, sd {sd:.2}, min {min:.2}, max {max:.2} ({} frames; a uniform spread over the mark period has sd {:.2})",
            phases.len(),
            summary(&intervals_ms(marks)).map_or(0.0, |m| m.0 / 12f64.sqrt())
        );
    }
}

fn save_frames(
    calibration: &HeadsetCalibration,
    series: &BTreeMap<(usize, CameraFrameKind), Series>,
) -> HmdResult<()> {
    if series.values().all(|s| s.saved.is_empty()) {
        return Ok(());
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let dir = super::captures_dir().join(format!("camera-{stamp}"));
    fs::create_dir_all(&dir)?;
    let dir = dir.canonicalize()?;
    for ((camera, kind), s) in series {
        for (j, frame) in s.saved.iter().enumerate() {
            let name = format!(
                "{}-{}-{:02}-seq{}.png",
                calibration.cameras[*camera].location,
                kind_name(*kind),
                j + 1,
                frame.sequence
            );
            let png = png::encode_grey(frame.width, frame.height, frame.rows());
            fs::write(dir.join(&name), png)?;
            println!(
                "Saved {} (mean brightness {:.1})",
                dir.join(&name).display(),
                frame.mean_brightness()
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_are_parsed() {
        let options = CameraOptions::parse(&[]).unwrap();
        assert_eq!(options.seconds, 3.0);
        assert_eq!(options.frame_rate, FrameRate::Hz90);
        let options = CameraOptions::parse(&[
            "--seconds", "1.5", "--save", "4", "--exposure", "1000", "--gain", "200", "--fps",
            "30",
        ])
        .unwrap();
        assert_eq!(
            options,
            CameraOptions {
                seconds: 1.5,
                save: 4,
                exposure_us: 1000,
                gain: 200,
                frame_rate: FrameRate::Hz30,
                controller_exposure_us: None,
                controller_gain: None,
            }
        );
        let options =
            CameraOptions::parse(&["--controller-exposure", "250", "--controller-gain", "128"]).unwrap();
        assert_eq!((options.controller_exposure_us, options.controller_gain), (Some(250), Some(128)));
        assert!(CameraOptions::parse(&["--controller-exposure", "9001"]).is_err());
        assert!(CameraOptions::parse(&["--controller-gain", "15"]).is_err());
        assert!(CameraOptions::parse(&["--seconds"]).is_err());
        assert!(CameraOptions::parse(&["--seconds", "0"]).is_err());
        assert!(CameraOptions::parse(&["--exposure", "10"]).is_err());
        assert!(CameraOptions::parse(&["--gain", "3"]).is_err());
        assert!(CameraOptions::parse(&["--fps", "60"]).is_err());
        assert!(CameraOptions::parse(&["--colour", "red"]).is_err());
    }

    #[test]
    fn statistics_helpers() {
        assert_eq!(intervals_ms(&[0, 1_000_000, 3_000_000]), vec![1.0, 2.0]);
        let (mean, sd, min, max) = summary(&[1.0, 3.0]).unwrap();
        assert_eq!((mean, sd, min, max), (2.0, 1.0, 1.0, 3.0));
        assert!(summary(&[]).is_none());
        let mut range = None;
        widen(&mut range, 5);
        widen(&mut range, 2);
        assert_eq!(range, Some((2, 5)));
        let mut range = None;
        widen(&mut range, 1.5f32);
        widen(&mut range, 0.5);
        assert_eq!(range, Some((0.5, 1.5)));
    }
}
