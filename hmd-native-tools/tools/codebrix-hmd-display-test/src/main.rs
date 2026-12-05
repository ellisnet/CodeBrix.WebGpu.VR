//! Leases the headset's panel, presents a stereo test pattern for a fixed time and reports
//! what happened: output, connector, mode, adapter, surface format and frame timing.
//!
//! Always time-limited: the run stops after `--seconds` (default 5), and a watchdog ends the
//! process if a frame ever hangs, so an unattended run can never hang the session.
//!
//! It exercises `codebrix-hmd-display` alone (no tracking, no lens correction: the copy pass) and
//! also checks the claims that crate makes about the desktop: the kernel's view of the
//! connector before, during and after the lease, that the lease is really given back (it
//! is leased again at the end, without a mode set), and, through `desktop_watch`, whether
//! the desktop's own panel stopped scanning out while the headset was switched on or off
//! (the blinks described in `codebrix_hmd_display`'s crate documentation). `pattern` is the test
//! image.
//!
//! # Running it
//!
//! The first check that the panel can be driven, before anything that tracks: the headset
//! plugged in (video and USB) and switched on, its profile found (`--profile`,
//! `CODEBRIX_HMD_PROFILE` or `~/.config/hmd/headset.profile.json`; it names the panel's
//! output by its EDID and gives its native mode), an X11 desktop that lists the headset as
//! a non-desktop output. `--list` shows what the X server offers (outputs, EDIDs, modes)
//! without leasing anything and without a profile: the headset's output should be there,
//! `non-desktop true`, with its native mode (2880x1600 at 90 Hz on the Samsung HMD Odyssey).
//!
//! While it runs (5 s by default) nobody need wear the headset, but looking into it shows
//! the pattern: in the left eye a red "L", in the right a blue "R" (swapped or missing
//! letters mean the halves are the wrong way round or one is not lit), a grid and a yellow
//! centre cross, and moving bars, a flipping square and a frame counter that should move
//! smoothly without tearing. Watch the desktop's own screen too: it should not blink.
//!
//! What it prints: the profile, the kernel's view of the connector before, during and after
//! the lease, the output, connector, CRTC, mode and Vulkan refresh, the adapter and surface,
//! the time to open; at the end the present timing (rate, intervals, late intervals, an
//! estimate of missed refreshes), whether the output could be leased again, and the
//! desktop watch's timeline. A good run: presents at the panel's rate (about 90 per second),
//! no or very few missed refreshes, "can be leased again, so the lease was given back", and
//! no "CRTC STOPPED" line in the timeline. "post-release check FAILED" means the lease was
//! not given back (no other program can take the panel until the X server frees it); a
//! "CRTC STOPPED ... (blink)" line means the desktop's panel stopped scanning out at that
//! point of the timeline.

mod desktop_watch;
mod pattern;

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use codebrix_hmd_display::{
    DisplayOptions, FrameStats, HmdDisplay, ModeRequest, OutputSelector, Summary, kernel_connector_state,
    list_outputs, options_for_profile, verify_output_leasable,
};

const USAGE: &str = "\
usage: hmd-display-test [--profile FILE] [--seconds N] [--mode WxH@Hz] [--output NAME] [--plane N]
                        [--capture FILE.ppm]
       hmd-display-test --list

  --profile FILE    the headset profile (else the file CODEBRIX_HMD_PROFILE names, else
                    ~/.config/hmd/headset.profile.json); it says which output is the
                    headset's (its EDID) and its native mode
  --seconds N       how long to present (1..=600, default 5)
  --mode WxH@Hz     panel mode (default: the profile's native mode), e.g. 2880x1600@90
  --output NAME     RandR output to lease (default: the one with the profile's EDID, or the
                    first non-desktop output when the profile names no EDID)
  --plane N         Vulkan display plane index (default 0)
  --capture FILE    write the last presented panel image to FILE as binary PPM
  --list            print outputs, their EDIDs and modes without leasing anything (needs no
                    profile)";

/// Frames at the start left out of the timing statistics (mode set, pipeline warm-up).
const WARM_UP_FRAMES: usize = 10;
/// How much longer than `--seconds` the watchdog lets the process live.
const WATCHDOG_GRACE: Duration = Duration::from_secs(20);

struct Args {
    profile: Option<PathBuf>,
    list: bool,
    seconds: u64,
    mode: Option<ModeRequest>,
    output: OutputSelector,
    plane: u32,
    capture: Option<String>,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args { profile: None, list: false, seconds: 5, mode: None, output: OutputSelector::default(), plane: 0, capture: None };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut value = |name: &str| it.next().ok_or_else(|| format!("{name} needs a value"));
        match arg.as_str() {
            "--list" => args.list = true,
            "--profile" => args.profile = Some(value("--profile")?.into()),
            "--seconds" => {
                args.seconds = value("--seconds")?.parse().map_err(|_| "--seconds needs a whole number".to_string())?;
                if !(1..=600).contains(&args.seconds) {
                    return Err("--seconds must be between 1 and 600".into());
                }
            }
            "--mode" => args.mode = Some(value("--mode")?.parse()?),
            "--output" => args.output = OutputSelector::Name(value("--output")?),
            "--plane" => args.plane = value("--plane")?.parse().map_err(|_| "--plane needs a number".to_string())?,
            "--capture" => args.capture = Some(value("--capture")?),
            "-h" | "--help" => return Err(String::new()),
            other => return Err(format!("unknown argument '{other}'")),
        }
    }
    Ok(args)
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            if !e.is_empty() {
                eprintln!("error: {e}");
            }
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    let result = if args.list { list() } else { run(&args) };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn list() -> Result<(), Box<dyn std::error::Error>> {
    for o in list_outputs()? {
        println!(
            "output {} (id {}): connector id {}, non-desktop {}, {}, crtc {}, possible crtcs {:?}",
            o.name,
            o.output_id,
            o.connector_id.map_or("none".to_string(), |c| c.to_string()),
            o.non_desktop,
            if o.connected { "connected" } else { "reported disconnected" },
            o.current_crtc,
            o.possible_crtcs
        );
        if let Some(edid) = &o.edid {
            println!("  EDID {edid}");
        }
        if let Some(state) = o.connector_id.and_then(kernel_connector_state) {
            println!("  kernel {state}");
        }
        for (i, m) in o.modes.iter().enumerate() {
            let preferred = if i < o.num_preferred { " (preferred)" } else { "" };
            println!("  mode 0x{:x} {}{preferred}", m.id, m);
        }
    }
    Ok(())
}

fn print_kernel_state(when: &str, connector_id: Option<u32>) {
    match connector_id.and_then(kernel_connector_state) {
        Some(state) => println!("kernel connector {when}: {state}"),
        None => println!("kernel connector {when}: not found in /sys/class/drm"),
    }
}

fn run(args: &Args) -> Result<(), Box<dyn std::error::Error>> {
    let (profile, located) = codebrix_hmd_profile::locate::require(args.profile.as_deref())?;
    println!("headset profile: {} (\"{}\", {} from {})", profile.name, profile.id, located.path.display(), located.origin);
    let options = options_for_profile(
        &profile,
        DisplayOptions { output: args.output.clone(), mode: args.mode.clone(), plane: args.plane, ..Default::default() },
    );
    let seconds = args.seconds;
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(seconds) + WATCHDOG_GRACE);
        eprintln!("watchdog: the run did not finish in time; exiting (the X server frees the lease)");
        std::process::exit(3);
    });

    let base = Instant::now();
    let mut markers: Vec<(f64, String)> = Vec::new();
    let mut mark = |text: &str| markers.push((base.elapsed().as_secs_f64() * 1000.0, text.to_string()));
    let watch = match desktop_watch::DesktopWatch::start(base) {
        Ok(w) => Some(w),
        Err(e) => {
            println!("desktop watch not available: {e}");
            None
        }
    };
    // Let the watcher record some undisturbed desktop vblanks first.
    std::thread::sleep(Duration::from_millis(500));

    // Find the connector first, only to report the kernel's view before anything happens.
    let outputs = list_outputs()?;
    let connector_id = outputs.iter().find(|o| options.output.matches(o)).and_then(|o| o.connector_id);
    print_kernel_state("before lease", connector_id);

    let opened = Instant::now();
    mark("open: start (CreateLease, DRM surface, device)");
    let mut display = HmdDisplay::open(&options)?;
    mark("open: done (nothing presented yet)");
    let info = display.info().clone();
    println!("output: {} (kernel connector id {}, CRTC {})", info.output_name, info.connector_id, info.crtc);
    println!("mode: {}", info.mode);
    println!(
        "Vulkan display mode refresh: {} mHz{}",
        info.vulkan_refresh_millihertz,
        if info.rejected_refresh_millihertz.is_empty() {
            " (the value computed from the timings)".to_string()
        } else {
            format!(" (rejected first: {:?})", info.rejected_refresh_millihertz)
        }
    );
    println!(
        "adapter: {} ({:?}, {:?}, driver {} {})",
        info.adapter.name, info.adapter.backend, info.adapter.device_type, info.adapter.driver, info.adapter.driver_info
    );
    println!("surface formats offered: {:?}", info.surface_formats);
    println!(
        "surface: format {:?} (compositor writes {:?}), present mode {:?}, max frame latency {}, capture {}",
        info.surface_format,
        info.target_format,
        info.present_mode,
        info.desired_maximum_frame_latency,
        if info.capture_supported { "supported" } else { "not supported" }
    );
    println!(
        "eyes: {}x{} x2 layers {:?}; multiview device feature {} (Rust only: not usable through the wgpu-native C API, not used here); GPU timestamps {}",
        info.eye_width,
        info.eye_height,
        info.eye_format,
        if info.multiview_enabled { "enabled" } else { "not available" },
        if info.timestamps_enabled { "enabled" } else { "not available" }
    );
    println!("open took {:.1} ms", opened.elapsed().as_secs_f64() * 1000.0);

    let pattern = pattern::TestPattern::new(display.device(), info.eye_format, info.eye_width, info.eye_height);
    let duration = Duration::from_secs(args.seconds);
    let start = Instant::now();
    let mut sampled_mid_run = false;
    let mut capture_requested = false;
    let mut frame_count = 0u64;
    loop {
        let elapsed = start.elapsed();
        if elapsed >= duration {
            // One more frame to capture, if asked for; it is the last frame of the run.
            if args.capture.is_none() || capture_requested {
                break;
            }
            capture_requested = display.request_capture();
            if !capture_requested {
                println!("capture: the surface does not allow reading the panel image back");
                break;
            }
        }
        let frame = display.begin_frame()?;
        let commands = pattern.render(display.device(), display.queue(), &frame, elapsed.as_secs_f32());
        display.end_frame(frame, [commands])?;
        if frame_count == 0 {
            mark("first frame presented (first present = mode set on the leased CRTC)");
        }
        frame_count += 1;
        if !sampled_mid_run && elapsed >= duration / 2 {
            sampled_mid_run = true;
            print_kernel_state("mid-run", Some(info.connector_id));
            println!("lease file descriptor open mid-run: {}", display.lease_fd_is_open());
        }
    }
    let run_time = start.elapsed();
    let stats = display.stats(WARM_UP_FRAMES);
    let all = display.stats(0);
    let capture = display.take_capture();
    let intervals = display.present_intervals_ms().to_vec();
    let fd_open_at_end = display.lease_fd_is_open();
    mark("close: start (surface dropped, then FreeLease)");
    display.close()?;
    mark("close: done (lease freed)");
    println!("lease file descriptor still open just before release: {fd_open_at_end}");
    println!("display closed, lease freed");
    print_kernel_state("after release", Some(info.connector_id));
    match verify_output_leasable(&options.output) {
        Ok(()) => println!("post-release check: {} can be leased again, so the lease was given back", info.output_name),
        Err(e) => println!("post-release check FAILED: {e}"),
    }
    mark("post-release lease check done (lease created and freed, no mode set)");
    // Keep watching a little so anything that follows the release is recorded too.
    std::thread::sleep(Duration::from_millis(1500));
    mark("watch end");

    if let (Some(path), Some(capture)) = (&args.capture, capture) {
        write_ppm(path, &capture)?;
        println!("captured panel image of frame {} ({:?}) written to {path}", capture.frame_index, capture.format);
    }
    print_stats(&stats, &all, run_time);
    print_interval_analysis(&intervals, stats.nominal_period_ms);
    if let Some(watch) = watch {
        print_desktop_timeline(watch.finish(), markers);
    }
    Ok(())
}

fn summary_line(name: &str, s: Option<Summary>) {
    match s {
        Some(s) => println!(
            "{name}: mean {:.3} ms, min {:.3}, max {:.3}, p99 {:.3}, sd {:.3} (n = {})",
            s.mean_ms, s.min_ms, s.max_ms, s.p99_ms, s.std_dev_ms, s.count
        ),
        None => println!("{name}: no samples"),
    }
}

fn print_stats(stats: &FrameStats, all: &FrameStats, run_time: Duration) {
    println!(
        "frames presented: {} in {:.3} s ({:.3} frames/s overall)",
        stats.frames_presented,
        run_time.as_secs_f64(),
        stats.frames_presented as f64 / run_time.as_secs_f64()
    );
    if let Some(ms) = stats.first_present_ms {
        println!("first present returned {ms:.1} ms after open (first frame + mode set)");
    }
    println!("nominal frame period: {:.4} ms ({:.4} Hz)", stats.nominal_period_ms, 1000.0 / stats.nominal_period_ms);
    if let Some(s) = stats.present_interval {
        println!("measured present rate (after {WARM_UP_FRAMES} warm-up frames): {:.4} Hz", 1000.0 / s.mean_ms);
    }
    summary_line("present interval", stats.present_interval);
    println!(
        "late intervals (> 1.5 periods): {} after warm-up, {} including warm-up",
        stats.late_intervals, all.late_intervals
    );
    summary_line("present interval incl. warm-up", all.present_interval);
    summary_line("begin_frame wait for a free image", stats.acquire_wait);
    summary_line("GPU time, test pattern (both eyes)", stats.gpu_app);
    summary_line("GPU time, compositing pass", stats.gpu_composite);
}

/// Checks the intervals against the panel's refresh: if presents are locked to its vblank,
/// the total time after warm-up is a whole number of refresh periods, one per interval
/// unless refreshes were missed. Single intervals can still jitter (a present returning
/// late is followed by one returning early), so the count is taken over the whole run.
fn print_interval_analysis(intervals_ms: &[f64], period_ms: f64) {
    let measured = intervals_ms.get(WARM_UP_FRAMES.min(intervals_ms.len())..).unwrap_or(&[]);
    if measured.is_empty() {
        return;
    }
    let total_ms: f64 = measured.iter().sum();
    let periods = total_ms / period_ms;
    println!(
        "{} intervals after warm-up span {total_ms:.3} ms = {periods:.3} refresh periods: about {} refresh(es) missed; {:.4} presents per second",
        measured.len(),
        (periods.round() as i64 - measured.len() as i64).max(0),
        1000.0 * measured.len() as f64 / total_ms
    );
    let late: Vec<String> = intervals_ms
        .iter()
        .enumerate()
        .filter(|(_, ms)| **ms > 1.5 * period_ms)
        .map(|(i, ms)| match intervals_ms.get(i + 1) {
            Some(next) => format!("frame {} after {ms:.2} ms (next after {next:.2} ms)", i + 1),
            None => format!("frame {} after {ms:.2} ms", i + 1),
        })
        .collect();
    if !late.is_empty() {
        println!("late presents: {}", late.join("; "));
    }
}

/// Prints the desktop watch: how regular the desktop CRTC's vblanks were, and one timeline
/// of this program's steps, RandR notifications and desktop vblank irregularities.
fn print_desktop_timeline(report: desktop_watch::Report, markers: Vec<(f64, String)>) {
    let (period, anomalies) = desktop_watch::vblank_anomalies(&report.vblanks);
    println!(
        "desktop watch: {} desktop vblanks recorded (usual period {period:.3} ms), {} irregular step(s), {} RandR notification(s)",
        report.vblanks.len(),
        anomalies.len(),
        report.events.len()
    );
    let mut timeline: Vec<(f64, String)> = markers.into_iter().map(|(t, s)| (t, format!("[run]     {s}"))).collect();
    timeline.extend(report.events.into_iter().map(|(t, s)| (t, format!("[x11]     {s}"))));
    timeline.extend(anomalies.into_iter().map(|(t, s)| (t, format!("[desktop] {s}"))));
    timeline.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (t, s) in timeline {
        println!("  {t:9.1} ms  {s}");
    }
}

/// Writes a capture as binary PPM (RGB), converting from the surface's byte order.
fn write_ppm(path: &str, capture: &codebrix_hmd_display::Capture) -> std::io::Result<()> {
    use codebrix_hmd_display::wgpu::TextureFormat as F;
    let bgra = matches!(capture.format, F::Bgra8Unorm | F::Bgra8UnormSrgb);
    let mut out = format!("P6\n{} {}\n255\n", capture.width, capture.height).into_bytes();
    out.reserve(capture.pixels.len() / 4 * 3);
    for px in capture.pixels.as_chunks::<4>().0 {
        if bgra {
            out.extend_from_slice(&[px[2], px[1], px[0]]);
        } else {
            out.extend_from_slice(&px[..3]);
        }
    }
    std::fs::write(path, out)
}
