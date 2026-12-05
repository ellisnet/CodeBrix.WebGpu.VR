//! Command-line tool for probing the headset and its motion controllers,
//! making recordings and evaluating the tracking offline.
//!
//! The full command list with every option is the `USAGE` text below
//! (`hmd-tool help`). Where each command lives:
//!
//! ```text
//! info, imu, screen                  this file (headset identity, calibration, motion sensor)
//! camera                             camera.rs     (cameras live, PNG samples)
//! record                             record.rs     (recordings under captures/NAME)
//! replay                             replay.rs     (integrity and statistics of a recording)
//! timeoffset                         timeoffset.rs (camera-to-motion-sensor time offset)
//! vio                                vio.rs        (head tracker over a recording, as fast as possible)
//! track                              track.rs      (the demo's live head-tracking path, no display)
//! controllers                        controllers.rs (find controllers, calibration, raw reports)
//! controller-track                   ctrltrack.rs  (offline LED tracking, room frames, own estimator)
//! controller-live                    ctrllive.rs   (the demo's live controller path, no display)
//! led-session, led-analyse           ledsession.rs (scripted LED experiments and their analysis)
//! led-check                          ledcheck.rs   (one sound-guided hardware session)
//! led-release                        ledrelease.rs (the LED release, checked by looking at the rings)
//! led-eval                           ledeval.rs    (the live LED tracking path over a recording)
//! led-sync-trace, led-sync-shadow    synctrace.rs  (what the LED sync loops did; loop versions compared)
//! (PNG writing for the commands)     png.rs
//! ```
//!
//! # Bringing up a headset with it
//!
//! The commands are ordered from "does the device answer at all" to "does the tracking
//! work". For a headset of this family on a new machine, or a sibling model with a profile
//! of its own (specs/headset-profile-schema.md), the useful order is:
//!
//! 1. `profile`: the profile parses, and this build can drive every part of it;
//!    `udev-rules`: the rules that let a normal user open the devices (setup/).
//! 2. `info`: the two HID devices are found and the stored calibration is read and
//!    decoded (identity, displays, motion sensor, cameras). A wrong calibration layout
//!    shows up here first.
//! 3. `imu`: the motion sensor streams at its rate, gravity reads about 9.81 m/s^2 when
//!    still, and the orientation follows the headset when it is turned.
//! 4. `camera`: the cameras stream, at the rates and in the frame layout the profile
//!    says, and how their times relate to the motion sensor's.
//! 5. `controllers`: the Bluetooth controllers are found, their calibration is read, and
//!    their buttons, motion and battery reports decode.
//! 6. `led-release`, then `led-check` or `led-session`: the controllers' LED rings
//!    follow the LED sync, are seen in the controller frames, and are handed back at
//!    the end.
//! 7. `record`, `replay`, `timeoffset`, `vio`, `track`, `controller-live`, `led-eval`:
//!    recordings and the tracking run over them (offline, repeatable), and the live
//!    paths without a display.
//!
//! Commands 2 to 6 need the device and a person; each module's documentation says what
//! the person does while the command runs, what it prints and what a good or a bad
//! result looks like. The commands that read a recording need no device.
//!
//! Recordings and logs go to the captures folder (`captures/` in the usage text), decided
//! when the tool runs by [`codebrix_hmd_core::captures_dir`]: `$CODEBRIX_HMD_CAPTURES`, else
//! `$XDG_DATA_HOME/codebrix-hmd/captures`, else `~/.local/share/codebrix-hmd/captures`,
//! else `codebrix-hmd/captures` in the system's temporary folder.

mod camera;
mod controllers;
mod ctrllive;
mod ctrltrack;
mod ledcheck;
mod ledeval;
mod ledrelease;
mod ledsession;
mod png;
mod profile;
mod record;
mod replay;
mod synctrace;
mod timeoffset;
mod track;
mod vio;

use std::fs;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use codebrix_hmd_core::glam::Vec3;
use codebrix_hmd_core::{
    CameraIntrinsics, DistortionModel, Headset, HeadsetCalibration, HeadsetEvent, HmdResult,
    ImuSample, OrientationFilter,
};
use codebrix_hmd_wmr::{ActivationOutcome, WmrHeadset};

const USAGE: &str = "usage: hmd-tool [--profile FILE] COMMAND ...

The headset profile describes the headset model (its devices, report layouts, display,
cameras, controllers and measured tracking defaults): --profile FILE, given anywhere on
the line; else the file the environment variable CODEBRIX_HMD_PROFILE names; else
~/.config/hmd/headset.profile.json. Commands that open the headset or the controllers
refuse to run without one. Commands that read a recording use the profile the recording
carries (profile.json in its folder); the profile found as above only for a recording
made before recordings carried one.

  hmd-tool profile         read and check the headset profile: what it describes, and
                           whether this build drives all of it
  hmd-tool udev-rules [--out FILE]
                           the udev rules the profile's devices need (standard output,
                           or FILE); install them with the install script beside the
                           shipped rules file
  hmd-tool info            identify the headset, read and summarise its calibration
  hmd-tool imu [seconds]   stream the motion sensor (default 5 s)
  hmd-tool screen on|off   run the profile's screen on/off command list (on the
                           Samsung HMD Odyssey models: feature report 0x12 of the
                           control device); the 2017 Samsung HMD Odyssey declares
                           no feature reports and its panels light whenever a
                           video signal is present, so on that model the command
                           may do nothing
  hmd-tool camera [--seconds N] [--save K] [--exposure E] [--gain G] [--fps 30|90]
                  [--controller-exposure US] [--controller-gain G]
                           capture from the head-tracking cameras (default 3 s,
                           2 frames saved per camera and kind, exposure 6000 us,
                           gain 127, 90 frames per second; controller frames at
                           the model's power-up settings, on the Samsung HMD Odyssey
                           0 us and gain 16) while the motion sensor streams; PNG
                           files go to captures/
  hmd-tool record [--seconds N] [--name NAME] [--fps 30|90] [--controller-frames]
                  [--controller-exposure US] [--controller-gain G]
                  [--controller-sweep US,US,.. [--sweep-step S]]
                  [--countdown S] [--exposure E --gain G] [--target B] [--knee US]
                  [--max-exposure US] [--raw]
                           record both cameras and the motion sensor into
                           captures/NAME (default 20 s, at most 600; 30 frames per
                           second; automatic exposure; 3 s countdown); with
                           --controller-frames (needs --fps 90) also the two
                           controller-tracking frames per room frame, at a fixed
                           exposure (default 0 us: black) and gain (default 16),
                           or cycling through the --controller-sweep exposures,
                           each held --sweep-step seconds (default 5);
                           --target B: the automatic exposure's target mean grey
                           level (default 80); --knee US: the longest exposure
                           before the gain is raised (default 2000); --max-exposure
                           US: the longest exposure (default 9000); --raw: images
                           stored uncompressed (default: compressed losslessly)
  hmd-tool replay DIR [--summary] [--export-frames K]
                           read a recording back: integrity, rates, gaps, drops,
                           brightness, clock fit; K frames per camera and kind as
                           PNG into DIR/frames; --summary: only the header and
                           summary.json
  hmd-tool timeoffset DIR [--search MS]
                           estimate the offset between frame times and the motion
                           sensor clock (needs a recording with head rotation)
  hmd-tool timeoffset --synthetic [--offset MS] [--seconds S] [--keep]
                           check the estimator on synthetic data with a known offset
  hmd-tool vio DIR [--truth still|rotation|loop|slide:METRES] [--plot FILE.png]
                   [--csv FILE] [--frames-csv FILE] [--debug-frames K]
                   [--time-offset MS] [--seconds S]
                   [--no-stereo] [--no-landmarks] [--no-fej] [--simulate-exposure F]
                           run the visual-inertial tracker over a recording as fast
                           as possible: states, tracking and update statistics,
                           processing time, drift under the stated truth; trajectory
                           as CSV (per motion sample, with the gyroscope and the
                           gyroscope-only orientation and bias) and as a top and
                           side view;
                           --frames-csv: per frame set exposure, rotation rate and
                           blur, points, losses, update statistics; K frame sets with
                           the tracked points drawn into DIR/vio-debug;
                           --simulate-exposure F: images as an F times shorter
                           exposure at the same gain would give (darker, noisier;
                           the blur is not taken out)
  hmd-tool track DIR|--live|--synthetic slide|wobble|rotation|still [--seconds S] [--speed X]
                 [--dropout FROM:TO] [--csv FILE] [--from S] [--preload] [--record NAME]
                 [--cpu-load N] [--timing] [--late-latch MS] [--plain-priorities]
                           run the demo's live head-tracking path (one owner of the
                           sensors, orientation path, tracker thread, pose fusion,
                           90 Hz render loop) in real time from a recording, the
                           live headset or a rendered synthetic recording with known
                           motion (default: a recording to its end, at most 600 s;
                           synthetic 10 s for slide, else 12 s; live 30 s), without
                           a display: states, smoothness, corrections, error against
                           the truth; --dropout leaves out the camera frames between
                           FROM and TO seconds; --from/--preload play S seconds of a
                           recording from memory (no decoding load, at most 180 s);
                           --record records the session to captures/NAME as the demo
                           does; --cpu-load adds N busy threads (other programs);
                           --timing keeps the demo's frame timing (late latch 5.5 ms,
                           or --late-latch) and reports late frames, per-thread CPU
                           and run-queue wait, and the rest of the system's load;
                           --plain-priorities leaves the render, sensor and writer
                           threads at default scheduling (for comparison)
  hmd-tool controllers [seconds] [--raw FILE] [--no-calibration]
                           find the Bluetooth motion controllers, read their
                           calibration (saved to captures/) and stream inputs,
                           motion, battery and unrecognised reports (default 10 s,
                           at most 600); --raw writes every report to captures/FILE
  hmd-tool controller-track DIR --controllers FILE --left CAL.json --right CAL.json
                  [--frames room|controller] [--debug-images K] [--debug-seq A,B,..]
                  [--time-offset MS] [--seconds S]
                           track the motion controllers by their LEDs over a camera
                           recording and a raw controller report file (hmd-tool
                           controllers --raw), with the head tracker for the head
                           pose: blobs, LED identification, pose, fusion with the
                           controllers' motion sensors, the controller-to-camera
                           time offset (estimated unless given); per-frame CSV and
                           K debug images (default 24) into DIR/controller-track
  hmd-tool controller-live DIR --controllers FILE --left CAL.json --right CAL.json
                  [--frames room|short|both] [--seconds S] [--compare] [--poses K]
  hmd-tool controller-live --live [--frames room|short|both] [--seconds S] [--compare]
                  [--controller-exposure US] [--controller-gain G]
                  (both forms also [--tuning JSON]: the settings file's
                  controller_tracking keys, e.g. '{\"led_sync\": true}'; and
                  [--time-offset MS] [--estimate-offset] [--optical-heading]
                  [--log]; frames are room unless --frames or the frames key
                  says otherwise; an option given wins over its --tuning key:
                  --frames over frames, --time-offset over time_offset_ms,
                  --estimate-offset over estimate_time_offset,
                  --controller-exposure and --controller-gain over exposure_us
                  and gain, the live controller frames' settings (default
                  the profile's: 400 us, gain 24 on the Samsung HMD Odyssey))
                           the demo's live controller path without a display, in real
                           time: the sensor pipeline over the recording (or the live
                           headset), the controller manager over the replayed report
                           file (or the real controllers), LED position tracking on its
                           thread and a 90 Hz render loop with the demo's timing that
                           asks for both controllers every frame; reports coverage,
                           smoothness, latency, cost, CPU per thread; --compare first
                           runs head tracking alone and compares the head tracker's
                           figures; --poses writes K frames' controller poses to
                           DIR/controller-live/poses.txt (hmd-demo --selftest-offscreen
                           DIR2 --controller-poses FILE draws them); --log writes
                           the per-frame-set log to DIR/controller-live/log.csv;
                           --optical-heading lets the LED-measured heading act on
                           the controllers (off by default)
  hmd-tool led-session --name NAME [--gain G] [--centre-offset US]
                           the scripted LED session (about 2.5 minutes, both
                           controllers switched on and held in front of the
                           headset): records the headset at 90 frames per second
                           with controller frames into captures/NAME and the
                           controllers' reports, timesyncs included, into
                           captures/NAME-controllers.txt, while stepping through
                           E1 (exposure 100-3000 us, no timesync), E2 (timesync on,
                           pulse offset over a whole cycle, then finely around the
                           best), E3 (intensity 50-399), E5 (right controller one
                           frame later) and a final step with the brightness loop;
                           prints and saves the answers (captures/NAME/led-analysis.txt)
  hmd-tool led-analyse DIR [--coverage] [--blobs FILE]
                           the same answers from the recording (also the re-run of a
                           led-check recording); --coverage also replays it through
                           the live controller path with the LEDs looked for in short
                           and in room frames; --blobs writes every blob of every
                           frame set to FILE (CSV) instead
  hmd-tool led-check --name NAME [--phases LETTERS|none] [--phase-seconds S] [--no-rerun]
                     [--train-type N] [--train-types] [--no-sound]
                           (--phases AB runs only those phases, beeps counting from 1;
                           none runs only the re-run; --phase-seconds: the standard
                           phase length, 5 to 60, default 15; --train-type 1 to 3: the
                           LED train type the timesyncs carry, 1 by default;
                           --train-types adds 3 s each of train types 2 and 3 to the
                           re-run; --no-sound runs without the cues)
                           one hardware session run by sound (about 3 minutes, both
                           controllers switched on): start cue (three rising tones),
                           8 phases of 15 s, E 12 s (A still, B slow sweeps, C arm's length,
                           D wrists, E fast, F crossed, G right one away and back,
                           H both on the lap, lifted back at two low beeps), each
                           announced by an animal call and as many beeps as its
                           number; then a re-run (intensity steps, each controller's
                           phase plateau); the win sound at the end. Everything at
                           the default LED tracking settings (--train-type aside),
                           recorded as led-session
                           records (captures/NAME, NAME-controllers.txt, calibrations),
                           and the LED sync loops' history in NAME-sync.txt
  hmd-tool led-release [--variant NAME] [--bright-seconds S] [--seconds S] [--intensity I]
                           check the LED release by looking at the rings (no headset,
                           no cameras; both controllers switched on): the controllers
                           are taken as a session takes them and their rings lit
                           (intensity I, default 200) for S seconds (default 5), then
                           released with variant NAME (reinit, the default: both rings
                           went idle on the Samsung HMD Odyssey; reset-sync: one ring
                           stayed lit dimly; dim and off-packet: not tried; none:
                           nothing sent - the ring keeps its last LED sync and stays
                           lit - as a control), one line per
                           controller saying what was sent and answered; the program
                           then stays alive --seconds (default
                           10) sending nothing more, so the rings can be watched while
                           it runs and after it has gone. Every program built on the
                           library takes the variant from the environment variable
                           CODEBRIX_HMD_LED_RELEASE (same names)
  hmd-tool led-eval DIR [--frames short|room|both] [--tuning JSON]
                    [--compare LABEL=FRAMES:JSON]... [--window NAME=FROM:TO]... [--csv FILE]
                    [--census-csv FILE] [--blobs-csv FILE] [--sync-csv FILE]
                    [--sync-replay FILE] [--controllers FILE --left CAL --right CAL]
                    [--head recorded|replayed|auto] [--stray-csv FILE]
                           the live LED tracking path over a recording, offline and
                           deterministic: per phase (the recording's notes) or window
                           and per hand: coverage, re-acquisitions, losses by cause,
                           state switches, the estimate's distance from the LED
                           poses, noise, cost; an LED census (LEDs never seen, lights
                           on the ring the model lacks); --compare runs other
                           settings over the same data (e.g. room=room:{});
                           --census-csv: every LED facing a camera in each accepted
                           pose of 10 LEDs or more, matched or not and the nearest
                           other blob; --blobs-csv: every blob of every frame set;
                           --sync-csv: per controller frame set and hand what the
                           LED sync loop is told (seen, LEDs, peak, energy) and the
                           offset and intensity then in effect (from the timesyncs
                           sent, see led-sync-trace); --sync-replay: the LED sync
                           loops of this build run over those observations (their
                           changes cannot change the recorded LEDs), their timeline
                           in the NAME-sync.txt format; --head: the head poses from
                           the recording's notes (the live head tracker's, needed for a
                           lean recording) or replayed over its room frames (auto:
                           notes for a lean recording); --stray-csv: blobs neither
                           controller's accepted pose explains
  hmd-tool led-sync-trace DIR [--csv FILE] [--status-csv FILE] [--controllers FILE]
                           what each controller's LED sync loop did live, from the
                           timesyncs sent (intensity exact, offset reconstructed by
                           replaying the driver's clock over the recorded reports):
                           every offset change, the intensity between, the
                           controllers' own sync status (status bytes 38-43)
  hmd-tool led-sync-shadow OBS.csv --centres L,R [--start L,R] [--timeline FILE]
                           this build's LED sync loops over the observations of
                           led-eval --sync-csv, with a model of the LEDs' pulse
                           (plateau, dim tail) around the given plateau centres:
                           per window the share of frames in view on the plateau,
                           in the tail or dark, for the loops and for the live
                           offsets; offline comparison of loop versions

captures/ above is the captures folder, decided when the tool runs: $CODEBRIX_HMD_CAPTURES
if set, else $XDG_DATA_HOME/codebrix-hmd/captures, else ~/.local/share/codebrix-hmd/captures,
else codebrix-hmd/captures in the system's temporary folder (created on first use).";

fn main() -> ExitCode {
    // Ctrl+C, SIGTERM and SIGHUP release the controllers' LED rings before the tool exits (any
    // command that drives the controllers; under the others the signal just ends the tool).
    if let Err(e) = codebrix_hmd_wmr::controller::release::install_signal_release(SIGNAL_RELEASE_BOUND, None) {
        eprintln!("hmd-tool: warning: Ctrl+C will not release the controllers' LEDs ({e})");
    }
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(message) = profile::take_option(&mut args) {
        return usage_error(&message);
    }
    let result = match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["profile"] => profile::check(),
        ["udev-rules"] => profile::write_udev_rules(None),
        ["udev-rules", "--out", file] => profile::write_udev_rules(Some(file)),
        ["info"] => info(),
        ["imu"] => imu(5.0),
        ["imu", seconds] => match seconds.parse::<f64>() {
            Ok(s) if s > 0.0 && s.is_finite() => imu(s),
            _ => return usage_error(&format!("not a positive number of seconds: {seconds}")),
        },
        ["screen", "on"] => screen(true),
        ["screen", "off"] => screen(false),
        ["camera", options @ ..] => match camera::CameraOptions::parse(options) {
            Ok(options) => camera::run(&options),
            Err(message) => return usage_error(&message),
        },
        ["record", options @ ..] => match record::RecordOptions::parse(options) {
            Ok(options) => record::run(&options),
            Err(message) => return usage_error(&message),
        },
        ["replay", options @ ..] => match replay::ReplayOptions::parse(options) {
            Ok(options) => replay::run(&options),
            Err(message) => return usage_error(&message),
        },
        ["timeoffset", options @ ..] => match timeoffset::TimeOffsetOptions::parse(options) {
            Ok(options) => timeoffset::run(&options),
            Err(message) => return usage_error(&message),
        },
        ["track", options @ ..] => match track::TrackOptions::parse(options) {
            Ok(options) => track::run(&options),
            Err(message) => return usage_error(&message),
        },
        ["vio", options @ ..] => match vio::VioOptions::parse(options) {
            Ok(options) => vio::run(&options),
            Err(message) => return usage_error(&message),
        },
        ["controller-track", options @ ..] => match ctrltrack::CtrlTrackOptions::parse(options) {
            Ok(options) => ctrltrack::run(&options),
            Err(message) => return usage_error(&message),
        },
        ["controller-live", options @ ..] => match ctrllive::CtrlLiveOptions::parse(options) {
            Ok(options) => ctrllive::run(&options),
            Err(message) => return usage_error(&message),
        },
        ["led-session", options @ ..] => match ledsession::SessionOptions::parse(options) {
            Ok(options) => ledsession::run_session(&options),
            Err(message) => return usage_error(&message),
        },
        ["led-check", options @ ..] => match ledcheck::LedCheckOptions::parse(options) {
            Ok(options) => ledcheck::run(&options),
            Err(message) => return usage_error(&message),
        },
        ["led-release", options @ ..] => match ledrelease::LedReleaseOptions::parse(options) {
            Ok(options) => ledrelease::run(&options),
            Err(message) => return usage_error(&message),
        },
        ["led-eval", options @ ..] => match ledeval::LedEvalOptions::parse(options) {
            Ok(options) => ledeval::run(&options),
            Err(message) => return usage_error(&message),
        },
        ["led-sync-trace", options @ ..] => match synctrace::SyncTraceOptions::parse(options) {
            Ok(options) => synctrace::run(&options),
            Err(message) => return usage_error(&message),
        },
        ["led-sync-shadow", options @ ..] => match synctrace::ShadowOptions::parse(options) {
            Ok(options) => synctrace::run_shadow(&options),
            Err(message) => return usage_error(&message),
        },
        ["led-analyse", options @ ..] => match ledsession::AnalyseOptions::parse(options) {
            Ok(options) => ledsession::run_analyse(&options),
            Err(message) => return usage_error(&message),
        },
        ["controllers", options @ ..] => match controllers::ControllersOptions::parse(options) {
            Ok(options) => controllers::run(&options),
            Err(message) => return usage_error(&message),
        },
        ["help"] | ["--help"] | ["-h"] => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        _ => return usage_error("unknown or missing command"),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("hmd-tool: {error}");
            ExitCode::FAILURE
        }
    }
}

/// How long a signal waits for the controllers' LED release before the tool exits: the
/// release's own bound plus a margin for the controllers' threads to notice the request
/// (they read reports every 10 to 20 ms).
const SIGNAL_RELEASE_BOUND: Duration = Duration::from_millis(700);

fn usage_error(message: &str) -> ExitCode {
    eprintln!("hmd-tool: {message}\n{USAGE}");
    ExitCode::from(2)
}

/// Opens the headset the profile describes and prints which devices were found.
fn open() -> HmdResult<WmrHeadset> {
    let headset = WmrHeadset::open(profile::required()?)?;
    let (sensors, control) = headset.device_infos();
    println!("Model:            {}", headset.model_name());
    println!(
        "Sensors device:   {} ({:04x}:{:04x} {})",
        sensors.node.display(),
        sensors.vendor_id,
        sensors.product_id,
        sensors.name
    );
    println!(
        "Control device:   {} ({:04x}:{:04x} {})",
        control.node.display(),
        control.vendor_id,
        control.product_id,
        control.name
    );
    Ok(headset)
}

/// The captures folder (decided at run time; see the crate documentation). The command
/// modules reach it as `super::captures_dir()` / `crate::captures_dir()`.
use codebrix_hmd_core::captures_dir;

/// Whether `name` is acceptable as a name under `captures/` (a plain
/// directory or file name).
fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && !name.starts_with('.')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}

/// `hmd-tool info`: identifies the headset and reads, decodes and prints its stored
/// calibration; the person only needs the headset plugged in (nothing to wear or move).
///
/// It prints the two HID devices found (the "HoloLens Sensors" device and the model's
/// companion control device, with their nodes and USB ids), how long the read-out took
/// (the configuration block is read in chunks of at most 30 bytes over the sensors
/// device, see `codebrix_hmd_wmr`'s read-out), the identity fields, then per display its size, visible
/// circle, affine and per-colour distortion, per motion sensor its bias, mix matrix and
/// position, per camera its size, focal length, principal point and position (metres,
/// in the HT0 camera's frame), and the rotations that take the accelerometer's and
/// gyroscope's axes into the crate-wide frame (+X right, +Y up, -Z forward). Finally it
/// saves the raw block and its decoded JSON as `captures/SERIAL-config-block.bin` and
/// `captures/SERIAL-config.json` (the stored calibration the offscreen modes can use).
///
/// A good result: every section present, the stored name one the profile knows (else a
/// NOTE line), no warnings. A failure to read (timeouts) points at the sensors device or
/// its permissions; a decode error or a NOTE points at a model whose calibration layout
/// differs from the profile's. For a model whose profile carries its calibration inline,
/// nothing is read from the device and nothing is saved.
fn info() -> HmdResult<()> {
    let mut headset = open()?;
    let started = Instant::now();
    let calibration = headset.read_calibration()?;
    // (None: the profile carries the calibration inline; nothing is read from the device.)
    let block = headset.config_block().cloned();
    match &block {
        Some(block) => {
            println!(
                "Calibration read: {} bytes in {:.2} s ({} unrelated reports skipped)",
                block.raw.len(),
                started.elapsed().as_secs_f64(),
                block.skipped_reports
            );
            let header = &block.header;
            println!("  JSON section:   offset {}, size {}", header.json_start, header.json_size);
        }
        None => println!("Calibration:      inline in the headset profile (nothing read from the device)"),
    }
    let id = &calibration.identity;
    println!("Manufacturer:     {}", id.manufacturer);
    println!("Device:           {}", id.device);
    println!("Serial:           {}", id.serial);
    println!("UID:              {}", id.uid);
    println!("Name:             {}", id.name);
    println!("Revision:         {}", id.revision);
    println!("Revision date:    {}", id.revision_date);
    let known = &headset.profile().headset.calibration_names;
    if block.is_some() && !known.is_empty() && !known.contains(&id.name) {
        println!("NOTE: the stored name is not one of the names the profile knows for this model: {known:?}");
    }
    print_calibration(&calibration);
    if let Some(config) = headset.config() {
        for warning in &config.warnings {
            println!("Warning: {warning}");
        }
        let t = &config.transforms;
        println!(
            "IMU axes into core frame: accel rotation {}, gyro rotation {}",
            format_quat(t.core_from_accel.orientation),
            format_quat(t.core_from_gyro.orientation)
        );
    }

    let Some(block) = block else { return Ok(()) };
    let dir = captures_dir();
    fs::create_dir_all(&dir)?;
    let base = if id.serial.is_empty() {
        "headset".to_string()
    } else {
        id.serial
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect()
    };
    let raw_path = dir.join(format!("{base}-config-block.bin"));
    let json_path = dir.join(format!("{base}-config.json"));
    fs::write(&raw_path, &block.raw)?;
    fs::write(&json_path, &block.json)?;
    println!("Saved {}", raw_path.canonicalize()?.display());
    println!("Saved {}", json_path.canonicalize()?.display());
    Ok(())
}

fn format_quat(q: codebrix_hmd_core::glam::Quat) -> String {
    let (axis, angle) = q.to_axis_angle();
    format!(
        "{:.1} deg about ({:.3}, {:.3}, {:.3})",
        angle.to_degrees(),
        axis.x,
        axis.y,
        axis.z
    )
}

fn print_calibration(calibration: &HeadsetCalibration) {
    for display in &calibration.displays {
        println!(
            "Display {:?}: size {}x{} px, visible centre ({:.1}, {:.1}) radius {:.1} px",
            display.eye,
            display.display_size[0],
            display.display_size[1],
            display.visible_center.x,
            display.visible_center.y,
            display.visible_radius
        );
        let a = display.affine;
        println!(
            "  affine rows: [{:.2} {:.2} {:.2}] [{:.2} {:.2} {:.2}] [{:.3} {:.3} {:.3}]",
            a.x_axis.x,
            a.y_axis.x,
            a.z_axis.x,
            a.x_axis.y,
            a.y_axis.y,
            a.z_axis.y,
            a.x_axis.z,
            a.y_axis.z,
            a.z_axis.z
        );
        println!(
            "  pose in HT0 frame: position ({:.4}, {:.4}, {:.4}) m, rotation {}",
            display.pose.position.x,
            display.pose.position.y,
            display.pose.position.z,
            format_quat(display.pose.orientation)
        );
        for (name, model) in ["red", "green", "blue"].iter().zip(&display.distortion) {
            match model {
                DistortionModel::Polynomial3K { center, k } => println!(
                    "  {name:5} Polynomial3K centre ({:.2}, {:.2}) k = [{:.4e}, {:.4e}, {:.4e}]",
                    center.x, center.y, k[0], k[1], k[2]
                ),
            }
        }
    }
    for sensor in &calibration.inertial_sensors {
        let m = sensor.mix_matrix;
        println!(
            "{:?}: bias ({:.5}, {:.5}, {:.5}), mix diagonal ({:.5}, {:.5}, {:.5}), position ({:.4}, {:.4}, {:.4}) m",
            sensor.kind,
            sensor.bias.x,
            sensor.bias.y,
            sensor.bias.z,
            m.x_axis.x,
            m.y_axis.y,
            m.z_axis.z,
            sensor.pose.position.x,
            sensor.pose.position.y,
            sensor.pose.position.z
        );
    }
    for camera in &calibration.cameras {
        let CameraIntrinsics::Rational6KT {
            principal_point,
            focal_length,
            metric_radius,
            ..
        } = camera.intrinsics;
        println!(
            "Camera {} {:?}: {}x{} px, focal ({:.4}, {:.4}), principal point ({:.4}, {:.4}), metric radius {:.3}, position ({:.4}, {:.4}, {:.4}) m",
            camera.location,
            camera.purpose,
            camera.sensor_size[0],
            camera.sensor_size[1],
            focal_length.x,
            focal_length.y,
            principal_point.x,
            principal_point.y,
            metric_radius,
            camera.pose.position.x,
            camera.pose.position.y,
            camera.pose.position.z
        );
    }
}

/// Prints events that are not motion samples.
fn print_other_event(elapsed: f64, event: &HeadsetEvent) {
    match event {
        HeadsetEvent::Imu(_) => {}
        HeadsetEvent::Proximity { near, raw } => {
            println!("[{elapsed:7.3}] proximity raw {raw} (near: {near})")
        }
        HeadsetEvent::Ipd { raw } => println!("[{elapsed:7.3}] IPD raw {raw}"),
        HeadsetEvent::Button { button, pressed } => {
            println!("[{elapsed:7.3}] button {button:?} pressed: {pressed}")
        }
        HeadsetEvent::Status { report } => {
            println!("[{elapsed:7.3}] status report {}", hex(report))
        }
        HeadsetEvent::DebugText { text } => println!("[{elapsed:7.3}] headset debug: {text}"),
        HeadsetEvent::Unknown { source, report } => println!(
            "[{elapsed:7.3}] unknown {source} report 0x{:02x} ({} bytes): {}",
            report[0],
            report.len(),
            hex(&report[..report.len().min(24)])
        ),
    }
}

/// Summarises the reports a HID report descriptor declares.
fn hmd_hidraw_reports(descriptor: &[u8]) -> String {
    codebrix_hmd_wmr::declared_reports(descriptor)
        .iter()
        .map(|r| format!("{:?} 0x{:02x} ({} bytes)", r.kind, r.id, r.bytes()))
        .collect::<Vec<_>>()
        .join(", ")
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Default)]
struct WindowStats {
    samples: u64,
    accel_sum: Vec3,
    accel_magnitude_sum: f64,
    gyro_magnitude_sum: f64,
}

/// `hmd-tool imu [seconds]`: streams the headset's motion sensor through the plain
/// orientation filter and prints, every 250 ms, the sample rate, the mean acceleration
/// (magnitude and vector), the mean rotation rate and the filter's yaw, pitch and roll;
/// other headset events (the companion device's wear sensor, lens-separation dial and
/// buttons where the profile maps them, status reports, the device's debug text, unknown
/// reports) are printed as they come.
///
/// What to do: leave the headset still on the desk for the first second or two (the
/// drift is measured from the orientation half a second in, and the gravity and bias
/// figures need stillness), then turn it slowly about each axis and watch the matching
/// angle follow (yaw about the vertical, pitch nodding, roll tilting sideways); put it on
/// and take it off, or turn the lens-separation dial, to see the companion's events.
///
/// The summary gives the samples per second by wall time and by the device's own
/// timestamps (100 ns ticks), the count of gaps over 2 ms and of timestamps that did not
/// increase, the mean gravity vector, the learned gyroscope bias and the drift since the
/// reference orientation. A good result on the Samsung HMD Odyssey: about 1000 samples per
/// second (250 reports of four samples each, as `codebrix_hmd_wmr::protocol` records),
/// no gaps or non-increasing timestamps, |a| about 9.81 m/s^2 pointing along +Y when the
/// headset is level, and a mean rotation rate near 0 at rest. A gravity vector along
/// another axis when level means the profile's or calibration's axis transforms are
/// wrong; "no input from the headset for 2 s" means the sensors device sends nothing (it
/// is opened but not streaming).
fn imu(seconds: f64) -> HmdResult<()> {
    let mut headset = open()?;
    headset.read_calibration()?;
    headset.start_sensors()?;
    println!("Motion sensor on; streaming for {seconds} s");

    let mut filter = OrientationFilter::default();
    let mut events = Vec::new();
    let started = Instant::now();
    let duration = Duration::from_secs_f64(seconds);
    let report_every = Duration::from_millis(250);
    let mut next_report = started + report_every;
    let mut window = WindowStats::default();
    let mut window_start = started;
    let mut total = WindowStats::default();
    let mut first_timestamp: Option<u64> = None;
    let mut last_timestamp: Option<u64> = None;
    let mut timestamp_gaps = 0u64;
    let mut non_increasing = 0u64;
    let mut reference_orientation = None;
    let mut last_event_at = Instant::now();

    while started.elapsed() < duration {
        events.clear();
        headset.poll_events(Duration::from_millis(100), &mut events)?;
        if events.is_empty() {
            if last_event_at.elapsed() > Duration::from_secs(2) {
                return Err(codebrix_hmd_core::HmdError::Timeout(
                    "no input from the headset for 2 s".to_string(),
                ));
            }
        } else {
            last_event_at = Instant::now();
        }
        let elapsed = started.elapsed().as_secs_f64();
        for event in &events {
            let HeadsetEvent::Imu(sample) = event else {
                print_other_event(elapsed, event);
                continue;
            };
            check_timestamps(
                sample,
                &mut last_timestamp,
                &mut timestamp_gaps,
                &mut non_increasing,
            );
            first_timestamp.get_or_insert(sample.timestamp_ns);
            filter.update(sample);
            for stats in [&mut window, &mut total] {
                stats.samples += 1;
                stats.accel_sum += sample.accel;
                stats.accel_magnitude_sum += sample.accel.length() as f64;
                stats.gyro_magnitude_sum += sample.gyro.length() as f64;
            }
        }
        // Measure drift from the orientation after the first half second.
        if reference_orientation.is_none() && elapsed >= 0.5 && filter.is_initialized() {
            reference_orientation = Some((elapsed, filter.orientation()));
        }
        if Instant::now() >= next_report {
            let window_seconds = window_start.elapsed().as_secs_f64();
            let n = window.samples.max(1) as f64;
            let mean = window.accel_sum / n as f32;
            let ypr = filter.yaw_pitch_roll();
            println!(
                "[{elapsed:7.3}] {:6.0} samples/s  |a| {:.3} m/s^2  a ({:+.3}, {:+.3}, {:+.3})  |w| {:.4} rad/s  yaw {:+8.3}  pitch {:+8.3}  roll {:+8.3} deg",
                window.samples as f64 / window_seconds,
                window.accel_magnitude_sum / n,
                mean.x,
                mean.y,
                mean.z,
                window.gyro_magnitude_sum / n,
                ypr.yaw.to_degrees(),
                ypr.pitch.to_degrees(),
                ypr.roll.to_degrees()
            );
            window = WindowStats::default();
            window_start = Instant::now();
            next_report += report_every;
        }
    }

    let wall = started.elapsed().as_secs_f64();
    let n = total.samples.max(1) as f64;
    let mean = total.accel_sum / n as f32;
    let (reports, bad_reports) = headset.sensor_report_counts();
    println!("--- summary ---");
    println!(
        "Samples:          {} in {:.2} s wall time = {:.1} samples/s ({} sensor reports, {} undecodable)",
        total.samples,
        wall,
        total.samples as f64 / wall,
        reports,
        bad_reports
    );
    if let (Some(first), Some(last)) = (first_timestamp, last_timestamp) {
        let span = (last - first) as f64 * 1e-9;
        println!(
            "Device clock:     {:.3} s span, {:.1} samples/s by device timestamps, {} gaps > 2 ms, {} non-increasing",
            span,
            (total.samples.saturating_sub(1)) as f64 / span.max(1e-9),
            timestamp_gaps,
            non_increasing
        );
    }
    println!(
        "Gravity:          mean |a| {:.4} m/s^2, mean vector ({:+.4}, {:+.4}, {:+.4}), |mean| {:.4}",
        total.accel_magnitude_sum / n,
        mean.x,
        mean.y,
        mean.z,
        mean.length()
    );
    println!(
        "Mean |gyro|:      {:.5} rad/s",
        total.gyro_magnitude_sum / n
    );
    let ypr = filter.yaw_pitch_roll();
    println!(
        "Final orientation: yaw {:+.3} pitch {:+.3} roll {:+.3} deg; learned gyro bias ({:+.5}, {:+.5}, {:+.5}) rad/s",
        ypr.yaw.to_degrees(),
        ypr.pitch.to_degrees(),
        ypr.roll.to_degrees(),
        filter.gyro_bias().x,
        filter.gyro_bias().y,
        filter.gyro_bias().z
    );
    if let Some((at, reference)) = reference_orientation {
        let drift = reference.angle_between(filter.orientation()).to_degrees() as f64;
        let span = wall - at;
        println!(
            "Drift:            {drift:.3} deg over the last {span:.2} s ({:.3} deg/s)",
            drift / span.max(1e-9)
        );
    }
    Ok(())
}

fn check_timestamps(
    sample: &ImuSample,
    last: &mut Option<u64>,
    gaps: &mut u64,
    non_increasing: &mut u64,
) {
    if let Some(previous) = *last {
        if sample.timestamp_ns <= previous {
            *non_increasing += 1;
        } else if sample.timestamp_ns - previous > 2_000_000 {
            *gaps += 1;
        }
    }
    *last = Some(sample.timestamp_ns);
}

/// `hmd-tool screen on|off`: runs the profile's `screenOn` or `screenOff` command list
/// (for "on", first the `activation` list if the headset was not yet activated), then
/// prints the activation list's feature-report reads (the bytes the device answered, an
/// error, or "skipped (not declared by the device)"), the reports the control device's
/// HID descriptor declares, and for 3 s whatever the companion device reports.
///
/// What to do: watch the panels (through the lenses, or with the headset on). On the 2017
/// Samsung HMD Odyssey the profile's lists are the reference driver's (activation: reads
/// of feature reports 0x16, 0x15, 0x14; screen: feature report 0x12 with 0x01 or 0x00).
/// OBSERVED there: the control device declares no feature reports, so the activation
/// reads are all skipped; the screen write is accepted without an error; the panels light
/// whenever a video signal reaches them, so whether the write does anything is unknown.
/// An unchanged picture is therefore the expected result on that model, not a fault. On
/// a model whose panels wait for the command, the panels going on or off is the test.
fn screen(on: bool) -> HmdResult<()> {
    let mut headset = open()?;
    headset.set_screens_on(on)?;
    for report in headset.activation_reports() {
        let id = report.report_id;
        match &report.outcome {
            ActivationOutcome::Data(bytes) => println!(
                "Activation: feature report 0x{id:02x} ({} bytes): {}",
                bytes.len(),
                hex(bytes)
            ),
            ActivationOutcome::Failed(error) => {
                println!("Activation: feature report 0x{id:02x}: error {error}")
            }
            ActivationOutcome::NotDeclared => println!(
                "Activation: feature report 0x{id:02x} skipped (not declared by the device)"
            ),
        }
    }
    println!("Screens {} command sent", if on { "on" } else { "off" });
    let (_, control) = headset.device_infos();
    if let Ok(descriptor) = control.report_descriptor() {
        let reports = hmd_hidraw_reports(&descriptor);
        println!("Control device declares: {reports}");
    }
    // Report what the companion device says for a few seconds.
    let started = Instant::now();
    let mut events = Vec::new();
    while started.elapsed() < Duration::from_secs(3) {
        events.clear();
        headset.poll_events(Duration::from_millis(100), &mut events)?;
        let elapsed = started.elapsed().as_secs_f64();
        for event in &events {
            print_other_event(elapsed, event);
        }
    }
    Ok(())
}
