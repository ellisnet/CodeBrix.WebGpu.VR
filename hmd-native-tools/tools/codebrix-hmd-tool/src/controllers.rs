//! `hmd-tool controllers`: find the motion controllers, read their firmware
//! information and calibration (saved as `captures/controller-SERIAL-*`),
//! and stream everything they send, flagging what the driver does not
//! recognise (unknown reports, unnamed button bits, status reports of
//! another length). `--raw` writes every report in the text format of
//! `codebrix_hmd_wmr::controller::raw_report_line`, which `controller-track`,
//! `controller-live`, `led-eval` and `led-sync-trace` replay.
//!
//! The driver itself is `codebrix_hmd_wmr::controller`.
//!
//! It is the first test of the motion controllers and needs no headset: each controller is
//! a Bluetooth HID device of its own (on the Samsung HMD Odyssey vendor 045e, product 065d
//! or 065b, as the profile's `controllers.models` says), and the tool talks to it over that
//! connection alone.
//!
//! Before it runs: pair and trust each controller once with the system's Bluetooth tools;
//! then switch both on with a short press of their Windows buttons. OBSERVED on the
//! Odyssey's controllers: once paired and trusted they connect by themselves when switched
//! on, while a connection started from the host times out. While it runs: press every
//! button, pull the trigger, move the thumbstick and touch the touchpad, and turn each
//! controller about its axes; leave the thumbstick untouched for the first moment, since
//! its rest offset is learnt then.
//!
//! What it prints, per controller:
//!
//! * the HID devices of the controllers' vendor with their bus, the hand (from the device
//!   name) and the controller's HID report descriptor;
//! * the firmware information (revision, calibration size, serial) and the calibration:
//!   the inertial sensors' bias, mix matrix and position, the span of the tracking LEDs'
//!   positions (32 LEDs on the Odyssey's controllers), the calibration's keys and
//!   warnings; the blocks are saved as `captures/controller-SERIAL-block0.bin`,
//!   `-block2.bin`, `-block3.bin` and `-calibration.json` (the files `controller-track`
//!   and `controller-live` take as `--left`/`--right`). A failed read still streams,
//!   with an identity calibration;
//! * every input report with the buttons held, trigger, thumbstick and touchpad and what
//!   changed ("changed: +grip -menu" ...; the trigger is an axis), battery reports (raw byte, and
//!   the percentage it is read as: on the Odyssey's controllers the byte runs from 0 to
//!   255), command replies, and every report the driver does not recognise;
//! * every 250 ms: the motion samples per second, mean acceleration and rotation rate,
//!   the orientation filter's yaw, pitch and roll, the battery, the raw temperature and the
//!   undecoded tail of the last status report;
//! * NOTE lines for button bits the profile's button map does not name and for status
//!   reports whose payload is not the 44 bytes the reference driver expects;
//! * the summary: status reports and the counts of odd ones, the thumbstick's rest offset
//!   and extremes, the sample rate by wall time and by device time, timestamp gaps over
//!   20 ms and non-increasing timestamps, the final orientation and learnt gyroscope bias.
//!
//! A good result on the Odyssey's controllers: about 200 motion samples per second each,
//! no gaps, |a| about 9.8 m/s^2 at rest, every button named, no UNRECOGNISED reports, no
//! NOTE lines. "nothing received for 3 s" means a controller asleep, out of range, or one
//! that did not understand the enable commands. This command does not drive the LED sync,
//! so the rings show only the controllers' own idle behaviour; at the end the driver's
//! stop still hands the rings back (`codebrix_hmd_wmr::controller::release`).

use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::time::{Duration, Instant};

use codebrix_hmd_core::glam::Vec3;
use codebrix_hmd_core::{
    ButtonSet, Controller, ControllerEvent, ControllerInput, HmdError, HmdResult, ImuSample,
    InertialSensorKind, OrientationFilter, yaw_pitch_roll,
};
use codebrix_hmd_wmr::controller::{
    BUS_BLUETOOTH, BUS_USB, FoundController, RAW_REPORTS_HEADER, WmrController, controller_vendor_hid_devices,
    find_controllers, models::controller_models, raw_report_line,
};

/// Longest streaming time accepted.
const MAX_SECONDS: f64 = 600.0;
/// How often the per-controller summary line is printed.
const REPORT_EVERY: Duration = Duration::from_millis(250);
/// How long a controller may stay silent before a warning is printed.
const SILENCE_WARNING: Duration = Duration::from_secs(3);

/// Options of the `controllers` command.
pub struct ControllersOptions {
    seconds: f64,
    raw: Option<String>,
    read_calibration: bool,
}

impl ControllersOptions {
    /// Parses `[seconds] [--raw FILE] [--no-calibration]`.
    pub fn parse(args: &[&str]) -> Result<Self, String> {
        let mut options = Self { seconds: 10.0, raw: None, read_calibration: true };
        let mut i = 0;
        while i < args.len() {
            match args[i] {
                "--raw" => {
                    let name = args.get(i + 1).ok_or("--raw needs a file name")?;
                    if name.is_empty() || name.contains('/') || name.starts_with('.') {
                        return Err(format!("--raw takes a plain file name (written under captures/), not {name:?}"));
                    }
                    options.raw = Some(name.to_string());
                    i += 1;
                }
                "--no-calibration" => options.read_calibration = false,
                "--vibrate" => {
                    return Err("vibration is not implemented: the references do not show how the controllers are told to vibrate".into());
                }
                value => match value.parse::<f64>() {
                    Ok(s) if s > 0.0 && s <= MAX_SECONDS => options.seconds = s,
                    _ => return Err(format!("not a number of seconds between 0 and {MAX_SECONDS}: {value}")),
                },
            }
            i += 1;
        }
        Ok(options)
    }
}

/// Everything kept about one controller while streaming.
struct Session {
    label: String,
    controller: WmrController,
    filter: OrientationFilter,
    input: Option<ControllerInput>,
    battery: Option<String>,
    samples: u64,
    window_samples: u64,
    window_accel: Vec3,
    window_accel_magnitude: f64,
    window_gyro_magnitude: f64,
    window_start: Instant,
    first_timestamp: Option<u64>,
    last_timestamp: Option<u64>,
    gaps: u64,
    non_increasing: u64,
    last_report_at: Instant,
    silence_warned: bool,
    last_unknown: Option<Vec<u8>>,
    unknown_repeats: u64,
    mismatch_printed: bool,
    unknown_bits_seen: u8,
}

impl Session {
    fn new(label: String, controller: WmrController) -> Self {
        let now = Instant::now();
        Self {
            label,
            controller,
            filter: OrientationFilter::default(),
            input: None,
            battery: None,
            samples: 0,
            window_samples: 0,
            window_accel: Vec3::ZERO,
            window_accel_magnitude: 0.0,
            window_gyro_magnitude: 0.0,
            window_start: now,
            first_timestamp: None,
            last_timestamp: None,
            gaps: 0,
            non_increasing: 0,
            last_report_at: now,
            silence_warned: false,
            last_unknown: None,
            unknown_repeats: 0,
            mismatch_printed: false,
            unknown_bits_seen: 0,
        }
    }

    fn sample(&mut self, sample: &ImuSample) {
        if let Some(previous) = self.last_timestamp {
            // The controllers send 200 motion samples per second (5 ms
            // apart); a step over 20 ms means several were lost.
            if sample.timestamp_ns <= previous {
                self.non_increasing += 1;
            } else if sample.timestamp_ns - previous > 20_000_000 {
                self.gaps += 1;
            }
        }
        self.last_timestamp = Some(sample.timestamp_ns);
        self.first_timestamp.get_or_insert(sample.timestamp_ns);
        self.filter.update(sample);
        self.samples += 1;
        self.window_samples += 1;
        self.window_accel += sample.accel;
        self.window_accel_magnitude += f64::from(sample.accel.length());
        self.window_gyro_magnitude += f64::from(sample.gyro.length());
    }

    fn flush_unknown_repeats(&mut self, elapsed: f64) {
        if self.unknown_repeats > 0 {
            println!("[{elapsed:7.3}] {} (previous unknown report repeated {} more times)", self.label, self.unknown_repeats);
            self.unknown_repeats = 0;
        }
    }

    fn event(&mut self, elapsed: f64, event: &ControllerEvent) {
        match event {
            ControllerEvent::Imu(sample) => self.sample(sample),
            ControllerEvent::Input(input) => {
                let previous = self.input.map_or(ButtonSet::EMPTY, |i| i.buttons);
                let changed: Vec<String> = previous
                    .changed(input.buttons)
                    .iter()
                    .map(|b| format!("{}{}", if input.buttons.contains(b) { "+" } else { "-" }, b.name()))
                    .collect();
                println!(
                    "[{elapsed:7.3}] {} input {}{}",
                    self.label,
                    format_input(input),
                    if changed.is_empty() { String::new() } else { format!("  changed: {}", changed.join(" ")) }
                );
                self.input = Some(*input);
            }
            ControllerEvent::Battery(level) => {
                let text = match level.percent {
                    Some(p) => format!("raw {} (read as {p} %)", level.raw),
                    None => format!("raw {} (not a percentage)", level.raw),
                };
                println!("[{elapsed:7.3}] {} battery {text}", self.label);
                self.battery = Some(text);
            }
            ControllerEvent::Status { report } => println!(
                "[{elapsed:7.3}] {} command reply 0x{:02x} ({} bytes): {}",
                self.label,
                report[0],
                report.len(),
                crate::hex(report)
            ),
            ControllerEvent::Unknown { report } => {
                if self.last_unknown.as_ref() == Some(report) {
                    self.unknown_repeats += 1;
                } else {
                    self.flush_unknown_repeats(elapsed);
                    println!(
                        "[{elapsed:7.3}] {} UNRECOGNISED report 0x{:02x} ({} bytes): {}",
                        self.label,
                        report.first().copied().unwrap_or(0),
                        report.len(),
                        crate::hex(report)
                    );
                    self.last_unknown = Some(report.clone());
                }
            }
        }
    }

    fn summary_line(&mut self, elapsed: f64) {
        self.flush_unknown_repeats(elapsed);
        let seconds = self.window_start.elapsed().as_secs_f64();
        let n = self.window_samples.max(1) as f64;
        let mean = self.window_accel / n as f32;
        let orientation = if self.filter.is_initialized() {
            let ypr = yaw_pitch_roll(self.filter.orientation());
            format!(
                "yaw {:+7.1} pitch {:+6.1} roll {:+7.1} deg",
                ypr.yaw.to_degrees(),
                ypr.pitch.to_degrees(),
                ypr.roll.to_degrees()
            )
        } else {
            "orientation not initialised (no usable gravity reading yet)".to_string()
        };
        let extra = match self.controller.last_report() {
            Some(r) => format!("  temp raw {}  tail {}", r.temperature, crate::hex(&r.tail)),
            None => String::new(),
        };
        println!(
            "[{elapsed:7.3}] {} {:5.0} samples/s  |a| {:.2} a ({:+.2}, {:+.2}, {:+.2})  |w| {:.3}  {orientation}  battery {}{extra}",
            self.label,
            self.window_samples as f64 / seconds.max(1e-9),
            self.window_accel_magnitude / n,
            mean.x,
            mean.y,
            mean.z,
            self.window_gyro_magnitude / n,
            self.battery.as_deref().unwrap_or("?"),
        );
        if let Some(r) = self.controller.last_report() {
            let bits = r.unknown_button_bits(&self.controller.found().model.decoding.buttons);
            if bits & !self.unknown_bits_seen != 0 {
                println!("[{elapsed:7.3}] {} NOTE: button bits the profile's button map does not name are set: 0x{bits:02x}", self.label);
                self.unknown_bits_seen |= bits;
            }
        }
        if !self.mismatch_printed && let Some(first) = self.controller.first_length_mismatch() {
            println!(
                "[{elapsed:7.3}] {} NOTE: status report with a {}-byte payload (Monado expects 44): {}",
                self.label,
                first.len() - 1,
                crate::hex(first)
            );
            self.mismatch_printed = true;
        }
        self.window_samples = 0;
        self.window_accel = Vec3::ZERO;
        self.window_accel_magnitude = 0.0;
        self.window_gyro_magnitude = 0.0;
        self.window_start = Instant::now();
    }
}

fn format_input(input: &ControllerInput) -> String {
    let buttons: Vec<&str> = input.buttons.iter().map(|b| b.name()).collect();
    let pad = match input.trackpad {
        Some(p) => format!("({:+.2}, {:+.2})", p.x, p.y),
        None => "none".to_string(),
    };
    format!(
        "buttons [{}] trigger {:.2} stick ({:+.2}, {:+.2}) pad {pad}",
        buttons.join(", "),
        input.trigger,
        input.thumbstick.x,
        input.thumbstick.y
    )
}

fn bus_name(bus: u16) -> &'static str {
    match bus {
        BUS_USB => "USB",
        BUS_BLUETOOTH => "Bluetooth",
        _ => "other bus",
    }
}

/// File-name friendly form of a text.
fn file_safe(text: &str) -> String {
    text.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect()
}

/// Prints the HID devices of the controllers' vendors and returns the controllers the
/// headset profile accepts among them.
fn discover() -> HmdResult<Vec<FoundController>> {
    let profile = crate::profile::required()?;
    let found = find_controllers(&profile)?;
    let models = controller_models(&profile)?;
    let vendors = controller_vendor_hid_devices(&profile)?;
    let mut vendor_ids: Vec<String> = models.iter().map(|m| format!("{:04x}", m.vendor_id)).collect();
    vendor_ids.dedup();
    println!("HID devices of vendor {}:", vendor_ids.join(", "));
    if vendors.is_empty() {
        println!("  none");
    }
    for d in &vendors {
        println!(
            "  {} {:04x}:{:04x} {} \"{}\"",
            d.node.display(),
            d.vendor_id,
            d.product_id,
            bus_name(d.bus),
            d.name
        );
    }
    if found.is_empty() {
        let supported: Vec<String> = models
            .iter()
            .map(|m| format!("{:04x}:{:04x} ({})", m.vendor_id, m.product_id, m.display_name))
            .collect();
        return Err(HmdError::NotFound(format!(
            "no motion controller connected over Bluetooth (looked for {}). Are they paired, switched on \
             and connected? (bluetoothctl devices Connected)",
            supported.join(", ")
        )));
    }
    Ok(found)
}

/// Prints what a controller's HID report descriptor declares.
fn print_descriptor(found: &FoundController) {
    match found.device.report_descriptor() {
        Ok(descriptor) => {
            println!("  report descriptor ({} bytes): {}", descriptor.len(), crate::hmd_hidraw_reports(&descriptor));
            println!("  descriptor bytes: {}", crate::hex(&descriptor));
        }
        Err(e) => println!("  report descriptor not readable: {e}"),
    }
}

/// Reads and prints the firmware information and calibration; saves the
/// blocks under captures/. Failures are printed, not returned: streaming
/// goes on with identity calibration.
fn read_calibration(session: &mut Session, dir: &std::path::Path) {
    let label = session.label.clone();
    let controller = &mut session.controller;
    let started = Instant::now();
    match controller.read_firmware_info() {
        Ok(info) => println!(
            "{label} firmware revision 0x{:08x}, calibration size {} bytes, serial \"{}\" ({:.2} s)",
            info.revision,
            info.calibration_size,
            info.serial,
            started.elapsed().as_secs_f64()
        ),
        Err(e) => println!("{label} FAILED to read the firmware information: {e}"),
    }
    let started = Instant::now();
    let result = if controller.firmware_info().is_some() { Some(controller.read_calibration()) } else { None };
    match &result {
        Some(Ok(calibration)) => {
            println!(
                "{label} calibration read in {:.2} s: {} tracking LEDs, {} inertial sensors",
                started.elapsed().as_secs_f64(),
                calibration.leds.len(),
                calibration.inertial_sensors.len()
            );
            for kind in [InertialSensorKind::Accelerometer, InertialSensorKind::Gyroscope, InertialSensorKind::Magnetometer] {
                if let Some(s) = calibration.inertial_sensor(kind) {
                    let m = s.mix_matrix;
                    println!(
                        "{label}   {kind:?}: bias ({:+.5}, {:+.5}, {:+.5}), mix diagonal ({:.4}, {:.4}, {:.4}), position ({:+.4}, {:+.4}, {:+.4}) m",
                        s.bias.x, s.bias.y, s.bias.z, m.x_axis.x, m.y_axis.y, m.z_axis.z,
                        s.pose.position.x, s.pose.position.y, s.pose.position.z
                    );
                }
            }
            if let Some(first) = calibration.leds.first() {
                let (min, max) = calibration.leds.iter().fold((first.position, first.position), |(lo, hi), l| {
                    (lo.min(l.position), hi.max(l.position))
                });
                println!(
                    "{label}   LED positions span x {:+.3}..{:+.3}, y {:+.3}..{:+.3}, z {:+.3}..{:+.3} m (core axes)",
                    min.x, max.x, min.y, max.y, min.z, max.z
                );
            }
            if let Some(config) = controller.config() {
                println!("{label}   CalibrationInformation keys: {}", config.calibration_keys.join(", "));
                for warning in &config.warnings {
                    println!("{label}   warning: {warning}");
                }
            }
        }
        Some(Err(e)) => println!("{label} FAILED to read the calibration: {e}"),
        None => {}
    }
    if result.as_ref().is_none_or(|r| r.is_err()) {
        println!("{label} streaming with identity calibration (motion samples only scaled and axis-flipped)");
    }
    let log = controller.exchange_log();
    println!("{label} firmware exchange: {} other reports skipped", log.skipped_reports);
    for note in &log.notes {
        println!("{label}   note: {note}");
    }

    // Save whatever was read, for later analysis.
    let base = match controller.firmware_info() {
        Some(info) if !info.serial.is_empty() => format!("controller-{}", file_safe(&info.serial)),
        _ => format!("controller-{}", file_safe(&label)),
    };
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    if let Some(info) = controller.firmware_info() {
        files.push((format!("{base}-block0.bin"), info.block0.clone()));
        files.push((format!("{base}-block3.bin"), info.block3.clone()));
    }
    if let Some(block) = controller.config_block() {
        files.push((format!("{base}-block2.bin"), block.raw.clone()));
        files.push((format!("{base}-calibration.json"), block.json.clone()));
    }
    for (name, bytes) in files {
        let path = dir.join(name);
        match fs::write(&path, bytes) {
            Ok(()) => println!("{label} saved {}", path.display()),
            Err(e) => println!("{label} could not save {}: {e}", path.display()),
        }
    }
}

fn write_raw(writer: &mut BufWriter<File>, sessions: &mut [Session]) -> std::io::Result<()> {
    for session in sessions {
        let (reports, discarded) = session.controller.take_raw_reports();
        if discarded > 0 {
            writeln!(writer, "# {}: {discarded} reports discarded (buffer full)", session.label)?;
        }
        for report in reports {
            writeln!(writer, "{}", raw_report_line(&report, session.label.trim()))?;
        }
    }
    Ok(())
}

/// Runs the command.
pub fn run(options: &ControllersOptions) -> HmdResult<()> {
    let found = discover()?;
    let dir = crate::captures_dir();
    fs::create_dir_all(&dir)?;

    let mut sessions = Vec::new();
    for (index, controller) in found.iter().enumerate() {
        let hand = match controller.hand {
            Some(hand) => format!("{hand:?}"),
            None => format!("Unknown{index}"),
        };
        let label = format!("{hand:>5}");
        println!(
            "{label}: {} {} \"{}\", hand {} (from the device name)",
            controller.model.display_name,
            controller.device.node.display(),
            controller.device.name,
            controller.hand.map_or("UNKNOWN".to_string(), |h| format!("{h:?}"))
        );
        print_descriptor(controller);
        match WmrController::open(controller) {
            Ok(opened) => sessions.push(Session::new(label, opened)),
            Err(e) => println!("{label}: could not open: {e}"),
        }
    }
    if sessions.is_empty() {
        return Err(HmdError::NotFound("no controller could be opened".into()));
    }

    let mut raw = match &options.raw {
        Some(name) => {
            let path = dir.join(name);
            let mut writer = BufWriter::new(File::create(&path)?);
            writeln!(writer, "{RAW_REPORTS_HEADER}")?;
            for s in &mut sessions {
                let d = &s.controller.found().device;
                writeln!(writer, "# {} = {} {:04x}:{:04x} \"{}\"", s.label.trim(), d.node.display(), d.vendor_id, d.product_id, d.name)?;
                s.controller.keep_raw_reports(true);
            }
            println!("Raw reports go to {}", path.display());
            Some(writer)
        }
        None => None,
    };

    for session in &mut sessions {
        if options.read_calibration {
            read_calibration(session, &dir);
        } else {
            println!("{} calibration not read (--no-calibration)", session.label);
        }
        match session.controller.start() {
            Ok(()) => println!("{} enable commands sent (status reports, motion sensor)", session.label),
            Err(e) => println!("{} FAILED to send the enable commands: {e}", session.label),
        }
    }
    if let Some(writer) = raw.as_mut() {
        write_raw(writer, &mut sessions)?;
    }

    println!("Streaming for {} s", options.seconds);
    let started = Instant::now();
    let duration = Duration::from_secs_f64(options.seconds);
    let mut next_report = started + REPORT_EVERY;
    let mut events = Vec::new();
    for s in &mut sessions {
        s.window_start = started;
        s.last_report_at = started;
    }
    while started.elapsed() < duration {
        for session in &mut sessions {
            events.clear();
            if let Err(e) = session.controller.poll_events(Duration::from_millis(2), &mut events) {
                println!("[{:7.3}] {} read error: {e}", started.elapsed().as_secs_f64(), session.label);
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            let elapsed = started.elapsed().as_secs_f64();
            if !events.is_empty() {
                session.last_report_at = Instant::now();
                session.silence_warned = false;
            } else if !session.silence_warned && session.last_report_at.elapsed() > SILENCE_WARNING {
                println!(
                    "[{elapsed:7.3}] {} WARNING: nothing received for {} s (asleep, out of range, or the enable commands not understood?)",
                    session.label,
                    SILENCE_WARNING.as_secs()
                );
                session.silence_warned = true;
            }
            for event in &events {
                session.event(elapsed, event);
            }
        }
        if Instant::now() >= next_report {
            let elapsed = started.elapsed().as_secs_f64();
            for session in &mut sessions {
                session.summary_line(elapsed);
            }
            if let Some(writer) = raw.as_mut() {
                write_raw(writer, &mut sessions)?;
            }
            next_report += REPORT_EVERY;
        }
    }

    let wall = started.elapsed().as_secs_f64();
    println!("--- summary ---");
    for session in &mut sessions {
        session.flush_unknown_repeats(wall);
        let c = session.controller.counters();
        println!(
            "{}: {} status reports ({} with a payload other than 44 bytes, {} too short, {} with an implausible timestamp), {} command replies, {} unrecognised",
            session.label, c.status_reports, c.length_mismatches, c.undecodable, c.rejected_timestamps, c.command_replies, c.unknown_reports
        );
        let offset = session.controller.thumbstick_rest_offset();
        let extremes = session.controller.thumbstick_extremes();
        println!(
            "{}: thumbstick rest offset {}; raw extremes seen {}",
            session.label,
            offset.map_or("not learnt (stick touched at the start?)".to_string(), |o| format!("({:+.3}, {:+.3})", o.x, o.y)),
            extremes.map_or("-".to_string(), |(lo, hi)| format!("x {:+.3} to {:+.3}, y {:+.3} to {:+.3}", lo.x, hi.x, lo.y, hi.y))
        );
        print!("{}: {} motion samples = {:.1}/s wall time", session.label, session.samples, session.samples as f64 / wall);
        if let (Some(first), Some(last)) = (session.first_timestamp, session.last_timestamp)
            && last > first
        {
            let span = (last - first) as f64 * 1e-9;
            print!(
                "; device clock {:.3} s span, {:.1}/s by device time, {} gaps > 20 ms, {} non-increasing",
                span,
                session.samples.saturating_sub(1) as f64 / span,
                session.gaps,
                session.non_increasing
            );
        }
        println!();
        if session.filter.is_initialized() {
            let ypr = yaw_pitch_roll(session.filter.orientation());
            let bias = session.filter.gyro_bias();
            println!(
                "{}: final yaw {:+.1} pitch {:+.1} roll {:+.1} deg, learned gyro bias ({:+.4}, {:+.4}, {:+.4}) rad/s",
                session.label,
                ypr.yaw.to_degrees(),
                ypr.pitch.to_degrees(),
                ypr.roll.to_degrees(),
                bias.x,
                bias.y,
                bias.z
            );
        }
        if let Err(e) = session.controller.stop() {
            println!("{}: stop failed: {e}", session.label);
        }
    }
    if let Some(mut writer) = raw {
        write_raw(&mut writer, &mut sessions)?;
        writer.flush()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_are_parsed() {
        let o = ControllersOptions::parse(&[]).unwrap();
        assert_eq!((o.seconds, o.raw.is_none(), o.read_calibration), (10.0, true, true));
        let o = ControllersOptions::parse(&["30", "--raw", "first.txt", "--no-calibration"]).unwrap();
        assert_eq!((o.seconds, o.raw.as_deref(), o.read_calibration), (30.0, Some("first.txt"), false));
        assert!(ControllersOptions::parse(&["--raw"]).is_err());
        assert!(ControllersOptions::parse(&["--raw", "../x"]).is_err());
        assert!(ControllersOptions::parse(&["--raw", "/tmp/x"]).is_err());
        assert!(ControllersOptions::parse(&["0"]).is_err());
        assert!(ControllersOptions::parse(&["601"]).is_err());
        assert!(ControllersOptions::parse(&["--vibrate"]).is_err());
    }
}
