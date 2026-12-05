//! `--selftest-offscreen DIR`: checks the motion controllers without the headset.
//!
//! Nothing of the headset is opened (no motion sensor, no cameras, no display, no output
//! lease): the lens optics come from the headset's calibration (its profile's inline
//! calibration, or a stored one in the captures folder, see [`stored_optics`]), the
//! GPU is opened without any display, and
//! the scene is rendered through the same [`Scene`] code as on the headset into two
//! offscreen eye textures (one render pass per eye). Two synthetic controllers go through
//! the same [`Controllers`] code as the real ones (discovery, calibration, tracking with
//! the orientation filter, parking until a menu tap aligns the heading, dropping and
//! re-adoption, head recentring), with scripted rotation and inputs, in real time. At
//! known moments both eye images are captured side by side (left eye left), half size,
//! into DIR as PPM files, with a line saying what each should show. Afterwards the GPU
//! time of the scene is measured with and without the controllers.
//!
//! Nothing needs to be connected and nobody does anything while it runs (about 16 s of
//! script, then the GPU timing); it needs a Vulkan GPU and, for a model whose calibration
//! is read from the headset, the stored calibration file named below. It prints a line per
//! second (frames rendered, each scripted controller's status line, as on the headset), a
//! line per capture ([`PROBES`]: what that image should show) and a summary of the GPU
//! times. A good run takes all twelve captures and each PPM shows what its line says (the
//! controllers' colours, parking, rays, input blocks, the recentre); the run fails with
//! "only N of 12 captures were taken" when the frame loop fell behind its script.
//!
//! `--controller-poses FILE` ([`draw_poses`]) draws instead the controller poses a live
//! run wrote (`hmd-tool controller-live --poses`), one image per line, to look at what the
//! LED tracking measured.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use codebrix_hmd_core::glam::{EulerRot, Mat3, Quat, Vec2, Vec3};
use codebrix_hmd_core::{ButtonSet, ControllerButton, ControllerInput, Hand, HeadsetIdentity, Pose, StereoOptics, view_matrix};
use codebrix_hmd_display::wgpu;
use codebrix_hmd_display::Eye;
use codebrix_hmd_tracking::controllers::{ControllerPositionSource, PositionQuery, TrackedControllerPose};
use codebrix_hmd_tracking::synthetic_controllers::{SyntheticControllerSource, SyntheticControllerSpec};
use codebrix_hmd_profile::{HeadsetCalibrationSource, HeadsetProfile};
use codebrix_hmd_wmr::config::WmrConfig;

use crate::controller_model::{TARGETS, ray, target_centre};
use crate::controllers::{Controllers, START_TEXT, head_pose, recentre_turn};
use crate::scene::{EyeView, Scene};

/// The eye texture size: the panel half (1440 x 1600) times the default render scale 1.4.
/// Fixed to the Samsung HMD Odyssey's panel: the profile's panel size is not consulted
/// (another model's images are rendered at this size too).
const EYE_SIZE: (u32, u32) = (2016, 2240);
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
/// How long the scripted part runs.
const SCRIPT_SECONDS: f64 = 15.6;
/// The head looks this far down (degrees) except while it turns.
const HEAD_PITCH: f32 = -20.0;
/// The head turns 60 degrees left from 13 to 14 s and is recentred at 14.5 s.
const TURN: (f64, f64, f32) = (13.0, 14.0, 60.0);
const RECENTRE_AT: f64 = 14.5;

/// One capture: when, file name, what it shows.
struct Probe {
    at: f64,
    name: &'static str,
    note: &'static str,
}

const PROBES: [Probe; 12] = [
    Probe { at: 0.3, name: "c00-no-controllers", note: "no controller connected: five grey targets in an arc, nothing else new" },
    Probe { at: 1.7, name: "c01-calibrating", note: "both found, reading their calibration: pulsing striped cubes, orange (left hand) and sky blue (right hand), below the view" },
    Probe { at: 3.6, name: "c02-parked", note: "tracked but not aligned yet: both PARKED, hovering front-left (orange) and front-right (sky blue), striped, pulsing inside white halos, no rays, a bold yellow arrow above each pointing down at its pulsing pink menu button; they do not follow the scripted controllers (which turn meanwhile)" },
    Probe { at: 4.4, name: "c03-aligned", note: "after a menu tap on each: solid rays straight ahead, to the floor about 6 m away (spots)" },
    Probe { at: 6.0, name: "c04-pointing-trigger", note: "right aims at the middle target with the trigger pulled (thick bright ray, yellow block grown, target sky blue); left aims at the leftmost target without trigger (thin ray, target pale)" },
    Probe { at: 7.6, name: "c05-inputs-a", note: "left: grip (red side blocks), menu (magenta), thumbstick right and clicked (yellow left panel, marker right); right: Windows (white block), trackpad clicked (bright green right panel) with the marker up-left, trigger half" },
    Probe { at: 8.5, name: "c06-inputs-b", note: "left: trackpad touched (dark green, marker down-right), thumbstick down, trigger 0.3; right: grip, menu, thumbstick up (marker up)" },
    Probe { at: 9.6, name: "c07-right-tracked-left-gone", note: "left switched off (gone); the right one's position comes from a (scripted) position source: drawn solid, not striped" },
    Probe { at: 10.6, name: "c08-left-calibrating", note: "the left one is back, reading its calibration: pulsing orange striped cube; right striped again" },
    Probe { at: 12.6, name: "c09-left-back-parked", note: "the left one tracks again and is parked again (front-left, pulsing, halo, yellow arrow at its menu button, no ray) until its next menu tap; right solid ray (still aligned), no arrow" },
    Probe { at: 14.2, name: "c10-head-turned-left", note: "head turned 60 deg left (yellow W wall ahead-left), the controllers turned with it: rays straight ahead to the green pillar" },
    Probe { at: 15.0, name: "c11-after-recentre", note: "recentred: the view is back to north (red N wall ahead); the controllers turned with the head: rays still straight ahead" },
];

/// Head orientation of the script at `t` (before recentring).
fn head_yaw_degrees(t: f64) -> f32 {
    let f = ((t - TURN.0) / (TURN.1 - TURN.0)).clamp(0.0, 1.0) as f32;
    TURN.2 * f * f * (3.0 - 2.0 * f)
}

fn head_orientation(t: f64) -> Quat {
    Quat::from_euler(EulerRot::YXZ, head_yaw_degrees(t).to_radians(), HEAD_PITCH.to_radians(), 0.0)
}

fn ease(f: f64) -> f64 {
    let f = f.clamp(0.0, 1.0);
    f * f * (3.0 - 2.0 * f)
}

/// Key orientations (time s, yaw deg, pitch deg), eased between keys over 0.5 s before
/// each key.
fn keyed(keys: Vec<(f64, f32, f32)>) -> impl Fn(f64) -> Quat + Send + Sync {
    move |t| {
        let mut yaw = keys[0].1;
        let mut pitch = keys[0].2;
        for &(at, y, p) in &keys[1..] {
            let f = ease((t - (at - 0.5)) / 0.5) as f32;
            yaw += (y - yaw) * f;
            pitch += (p - pitch) * f;
        }
        Quat::from_euler(EulerRot::YXZ, yaw.to_radians(), pitch.to_radians(), 0.0)
    }
}

/// Yaw and pitch (degrees) that make `hand`'s ray, from where the stand-in model puts the
/// controller for `head`, pass through `target`.
fn aim(hand: Hand, head: &Pose, target: Vec3) -> (f32, f32) {
    let placeholder = codebrix_hmd_core::PlaceholderPosition::default();
    let mut q = Quat::IDENTITY;
    for _ in 0..12 {
        let (origin, _) = ray(placeholder.position(Some(hand), head, q), q);
        let d = (target - origin).normalize();
        let yaw = (-d.x).atan2(-d.z);
        let pitch = d.y.asin();
        q = Quat::from_euler(EulerRot::YXZ, yaw, pitch, 0.0);
    }
    let (yaw, pitch, _) = q.to_euler(EulerRot::YXZ);
    (yaw.to_degrees(), pitch.to_degrees())
}

/// Inputs held over time spans: (from, until, input); a trigger ramp `trigger` (from,
/// until) from 0 to 1 and held.
fn spans(list: Vec<(f64, f64, ControllerInput)>, trigger: Option<(f64, f64, f64)>) -> impl Fn(f64) -> ControllerInput + Send + Sync {
    move |t| {
        let mut input = list.iter().find(|(a, b, _)| (*a..*b).contains(&t)).map_or_else(ControllerInput::default, |s| s.2);
        if let Some((a, b, until)) = trigger
            && t >= a
            && t < until
        {
            input.trigger = input.trigger.max(((t - a) / (b - a)).clamp(0.0, 1.0) as f32);
        }
        input
    }
}

fn held(buttons: &[ControllerButton]) -> ButtonSet {
    buttons.iter().fold(ButtonSet::EMPTY, |s, b| s.with(*b, true))
}

/// The two scripted controllers.
fn script(start: Instant) -> SyntheticControllerSource {
    let head = head_pose(head_orientation(5.0), Vec3::ZERO);
    let (l_yaw, l_pitch) = aim(Hand::Left, &head, target_centre(0));
    let (r_yaw, r_pitch) = aim(Hand::Right, &head, target_centre(2));
    let menu_tap = (3.8, 4.0, ControllerInput { buttons: held(&[ControllerButton::Menu]), ..Default::default() });
    // Held relative to where the head is turned (the head turns from 13 to 14 s).
    let turn = |keys: Vec<(f64, f32, f32)>| {
        let base = keyed(keys);
        move |t: f64| Quat::from_rotation_y(head_yaw_degrees(t).to_radians()) * base(t)
    };
    let mut left = SyntheticControllerSpec::new(Some(Hand::Left), "scripted left");
    left.present = vec![(0.4, 9.0), (10.0, f64::INFINITY)];
    left.calibration_time = Duration::from_millis(1200);
    left.battery_raw = 230;
    left.orientation = Arc::new(turn(
        vec![(0.0, 40.0, -10.0), (3.5, 0.0, -10.0), (5.0, l_yaw, l_pitch), (7.0, 0.0, -35.0), (13.0, 0.0, -10.0)],
    ));
    left.input = Arc::new(spans(
        vec![
            menu_tap,
            (
                7.0,
                8.0,
                ControllerInput {
                    buttons: held(&[ControllerButton::Grip, ControllerButton::Menu, ControllerButton::ThumbstickClick]),
                    thumbstick: Vec2::new(1.0, 0.0),
                    ..Default::default()
                },
            ),
            (
                8.0,
                8.9,
                ControllerInput {
                    buttons: held(&[ControllerButton::TrackpadTouch]),
                    trackpad: Some(Vec2::new(0.5, -0.5)),
                    thumbstick: Vec2::new(0.0, -1.0),
                    trigger: 0.3,
                    ..Default::default()
                },
            ),
        ],
        None,
    ));
    let mut right = SyntheticControllerSpec::new(Some(Hand::Right), "scripted right");
    right.present = vec![(0.4, f64::INFINITY)];
    right.calibration_time = Duration::from_millis(1200);
    right.battery_raw = 120;
    right.orientation = Arc::new(turn(
        vec![(0.0, -40.0, -10.0), (3.5, 0.0, -10.0), (5.0, r_yaw, r_pitch), (7.0, 0.0, -35.0), (13.0, 0.0, -10.0)],
    ));
    right.input = Arc::new(spans(
        vec![
            menu_tap,
            (
                7.0,
                8.0,
                ControllerInput {
                    buttons: held(&[ControllerButton::System, ControllerButton::TrackpadTouch, ControllerButton::TrackpadClick]),
                    trackpad: Some(Vec2::new(-0.6, 0.6)),
                    trigger: 0.5,
                    ..Default::default()
                },
            ),
            (
                8.0,
                8.9,
                ControllerInput {
                    buttons: held(&[ControllerButton::Grip, ControllerButton::Menu]),
                    thumbstick: Vec2::new(0.0, 1.0),
                    ..Default::default()
                },
            ),
        ],
        Some((5.2, 5.6, 6.6)),
    ));
    SyntheticControllerSource::new(start, vec![left, right])
}

/// A position estimator stand-in: the right controller is "tracked" from 9.2 to 10.2 s,
/// 15 cm right of and 10 cm above the stand-in position.
struct ScriptedPositions {
    start: Instant,
}

impl ControllerPositionSource for ScriptedPositions {
    fn tracked_pose(&self, query: &PositionQuery<'_>) -> Option<TrackedControllerPose> {
        let t = self.start.elapsed().as_secs_f64();
        (query.hand == Hand::Right && (9.2..10.2).contains(&t)).then(|| TrackedControllerPose {
            position: codebrix_hmd_core::PlaceholderPosition::default().position(Some(Hand::Right), &query.head, query.orientation)
                + Vec3::new(0.15, 0.1, 0.0),
            orientation: None,
            position_tracked: true,
            heading_measured: false,
        })
    }
}

/// The GPU without any display.
struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    name: String,
    timestamps: bool,
}

fn open_gpu() -> Result<Gpu, Box<dyn std::error::Error>> {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::VULKAN;
    let instance = wgpu::Instance::new(desc);
    let adapter = pollster(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))?;
    let timestamps = adapter.features().contains(wgpu::Features::TIMESTAMP_QUERY);
    let (device, queue) = pollster(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("hmd-demo offscreen"),
        required_features: if timestamps { wgpu::Features::TIMESTAMP_QUERY } else { wgpu::Features::empty() },
        ..Default::default()
    }))?;
    Ok(Gpu { device, queue, name: adapter.get_info().name, timestamps })
}

/// Drives a wgpu future to completion (they are ready at once on native).
fn pollster<F: Future>(future: F) -> F::Output {
    let mut future = std::pin::pin!(future);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(v) = future.as_mut().poll(&mut cx) {
            return v;
        }
        std::thread::yield_now();
    }
}

/// A headset's optics without the headset: the profile's inline calibration, or, for a
/// model that supplies its calibration itself, the stored calibration of one headset of it,
/// `PROFILE-ID-calibration.json` in the captures folder (decided at run time,
/// [`crate::captures_dir`]; the same file name as codebrix-hmd-runtime's offscreen mode
/// uses: `samsung-hmd-odyssey-calibration.json` for the Samsung HMD Odyssey). That file is
/// read at run time and is part of no build: put there a development headset's
/// calibration from a test fixture, or the configuration `hmd-tool info` saves as
/// `SERIAL-config.json` in the captures folder, copied to that name.
fn stored_optics(profile: &HeadsetProfile) -> Result<StereoOptics, Box<dyn std::error::Error>> {
    let calibration = match &profile.calibration {
        HeadsetCalibrationSource::Inline(inline) => (**inline).clone(),
        HeadsetCalibrationSource::Device(_) => {
            let path = crate::captures_dir().join(format!("{}-calibration.json", profile.id));
            let json = std::fs::read(&path).map_err(|e| {
                format!(
                    "{}: {e} (the stored calibration of a {} is needed here: copy one there, for example the configuration that hmd-tool info saves as SERIAL-config.json)",
                    path.display(),
                    profile.name
                )
            })?;
            WmrConfig::parse(&json)?.to_core(HeadsetIdentity::default())
        }
    };
    Ok(StereoOptics::from_calibration(&calibration)?)
}

fn eye_views(optics: &StereoOptics, head: &Pose) -> [EyeView; 2] {
    let poses = optics.eye_poses_with_separation(optics.eye_separation());
    [0usize, 1].map(|i| {
        let fov = optics.eyes[i].fov;
        let in_world = head.mul_pose(&poses[i]);
        EyeView {
            view_proj: fov.projection(0.05, 400.0) * view_matrix(&in_world),
            eye_to_world: Mat3::from_quat(in_world.orientation),
            fov_tangents: fov.tangents().map(|t| t as f32),
            position: in_world.position,
        }
    })
}

struct Targets {
    textures: [wgpu::Texture; 2],
    views: [wgpu::TextureView; 2],
}

fn targets(device: &wgpu::Device) -> Targets {
    let textures = [0, 1].map(|_| {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some("hmd-demo offscreen eye"),
            size: wgpu::Extent3d { width: EYE_SIZE.0, height: EYE_SIZE.1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        })
    });
    let views = [0, 1].map(|i| textures[i].create_view(&Default::default()));
    Targets { textures, views }
}

/// Reads both eye images back and writes them side by side at half size as binary PPM.
fn capture(gpu: &Gpu, eyes: &Targets, path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let (w, h) = EYE_SIZE;
    let row = w * 4;
    let padded = row.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let mut images = Vec::new();
    for texture in &eyes.textures {
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("hmd-demo offscreen readback"),
            size: u64::from(padded * h),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(padded), rows_per_image: Some(h) },
            },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        gpu.queue.submit([encoder.finish()]);
        buffer.map_async(wgpu::MapMode::Read, .., |_| {});
        gpu.device.poll(wgpu::PollType::wait_indefinitely())?;
        images.push(buffer.get_mapped_range(..).to_vec());
    }
    let (hw, hh) = (w / 2, h / 2);
    let mut out = format!("P6\n{} {}\n255\n", hw * 2, hh).into_bytes();
    for y in 0..hh {
        for image in &images {
            for x in 0..hw {
                for c in 0..3 {
                    let at = |dx: u32, dy: u32| u32::from(image[((2 * y + dy) * padded + (2 * x + dx) * 4 + c) as usize]);
                    out.push(((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1) + 2) / 4) as u8);
                }
            }
        }
    }
    std::fs::write(path, out)?;
    Ok(())
}

/// GPU time (ms) of both eyes' scene passes, mean over `frames` frames after a warm-up.
fn gpu_time(gpu: &Gpu, scene: &mut Scene, eyes: &Targets, views: &[EyeView; 2], frames: usize) -> Option<f64> {
    if !gpu.timestamps {
        return None;
    }
    let set = gpu.device.create_query_set(&wgpu::QuerySetDescriptor { label: None, ty: wgpu::QueryType::Timestamp, count: 2 });
    let resolve = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 16,
        usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let period = f64::from(gpu.queue.get_timestamp_period());
    let mut times = Vec::new();
    for i in 0..frames + 20 {
        let readback = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 16,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let commands = scene.render_to(&gpu.device, &gpu.queue, EYE_SIZE, [&eyes.views[0], &eyes.views[1]], views, |eye| {
            Some(wgpu::RenderPassTimestampWrites {
                query_set: &set,
                beginning_of_pass_write_index: (eye == Eye::Left).then_some(0),
                end_of_pass_write_index: (eye == Eye::Right).then_some(1),
            })
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.resolve_query_set(&set, 0..2, &resolve, 0);
        encoder.copy_buffer_to_buffer(&resolve, 0, &readback, 0, Some(16));
        gpu.queue.submit([commands, encoder.finish()]);
        readback.map_async(wgpu::MapMode::Read, .., |_| {});
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
        let t: Vec<u64> = readback.get_mapped_range(..).as_chunks::<8>().0.iter().map(|c| u64::from_le_bytes(*c)).collect();
        if i >= 20 {
            times.push(t[1].saturating_sub(t[0]) as f64 * period / 1e6);
        }
    }
    Some(times.iter().sum::<f64>() / times.len() as f64)
}

/// Runs the offscreen self-test into `dir`.
pub fn run(profile: &HeadsetProfile, dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(dir)?;
    let optics = stored_optics(profile)?;
    let gpu = open_gpu()?;
    println!(
        "offscreen self-test: no headset device and no display opened; GPU {} ({}); optics from the stored calibration; eye images {}x{}",
        gpu.name,
        if gpu.timestamps { "with timestamps" } else { "no timestamps" },
        EYE_SIZE.0,
        EYE_SIZE.1
    );
    println!("{START_TEXT}");
    let mut scene = Scene::new(&gpu.device, FORMAT);
    let eyes = targets(&gpu.device);
    let start = Instant::now();
    let source = Arc::new(script(start));
    let mut controllers = Controllers::start(source)?;
    controllers.manager().set_position_source(Some(Arc::new(ScriptedPositions { start })));
    let mut recentre = Quat::IDENTITY;
    let mut recentred = false;
    let mut probe = 0;
    let mut next_status = 1.0;
    let mut frames = 0u64;
    let period = Duration::from_secs_f64(1.0 / 90.0);
    loop {
        let t = start.elapsed().as_secs_f64();
        if t >= SCRIPT_SECONDS {
            break;
        }
        // Both Windows buttons (the recentre chord): the head's heading becomes straight
        // ahead, and the controllers turn with it.
        if !recentred && t >= RECENTRE_AT {
            recentred = true;
            let before = recentre * head_orientation(t);
            let (yaw, _, _) = head_orientation(t).to_euler(EulerRot::YXZ);
            recentre = Quat::from_rotation_y(-yaw);
            let turn = recentre_turn(before, recentre * head_orientation(t));
            controllers.turn_world(turn);
            println!("[{t:6.1} s] (scripted) both Windows buttons: recentred; controllers turned {:+.1} deg with the head", turn.to_degrees());
        }
        let now = Instant::now();
        let head = head_pose(recentre * head_orientation(t), Vec3::ZERO);
        let list = controllers.update(now, &head, start.elapsed());
        scene.set_interaction(&gpu.queue, &list);
        let views = eye_views(&optics, &head);
        let commands = scene.render_to(&gpu.device, &gpu.queue, EYE_SIZE, [&eyes.views[0], &eyes.views[1]], &views, |_| None);
        gpu.queue.submit([commands]);
        frames += 1;
        if let Some(p) = PROBES.get(probe)
            && t >= p.at
        {
            probe += 1;
            let path = dir.join(format!("{}.ppm", p.name));
            capture(&gpu, &eyes, &path)?;
            let (yaw, pitch, _) = head.orientation.to_euler(EulerRot::YXZ);
            println!(
                "[{t:6.1} s] selftest capture {} (head yaw {:+.1} pitch {:+.1} deg): {}",
                path.display(),
                yaw.to_degrees(),
                pitch.to_degrees(),
                p.note
            );
        }
        if t >= next_status {
            next_status += 1.0;
            println!("[{t:6.1} s] {frames} frames rendered");
            for line in controllers.status_lines() {
                println!("{line}");
            }
        }
        let _ = gpu.device.poll(wgpu::PollType::Poll);
        std::thread::sleep(period.saturating_sub(now.elapsed()));
    }
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());

    // GPU cost: the same view with no interactive boxes, with the targets only, and with
    // both controllers as they are at the end (pointing ahead, rays to the floor).
    let head = head_pose(head_orientation(7.6), Vec3::ZERO);
    let views = eye_views(&optics, &head);
    let busy = controllers.update(Instant::now(), &head, start.elapsed());
    let targets_only = &busy[..TARGETS.len().min(busy.len())];
    let mut measured = Vec::new();
    for (name, list) in [("scene alone", &busy[..0]), ("scene + targets", targets_only), ("scene + targets + 2 controllers", &busy[..])] {
        scene.set_interaction(&gpu.queue, list);
        measured.push((name, list.len(), gpu_time(&gpu, &mut scene, &eyes, &views, 300)));
    }
    println!("summary:");
    println!("  {frames} frames rendered offscreen in {:.1} s", start.elapsed().as_secs_f64());
    for (name, boxes, ms) in &measured {
        println!(
            "  GPU time of both eyes at {}x{}, {name} ({boxes} extra boxes): {}",
            EYE_SIZE.0,
            EYE_SIZE.1,
            ms.map_or("not measured (no timestamps)".to_string(), |ms| format!("{ms:.3} ms"))
        );
    }
    if let (Some(base), Some(with)) = (measured[0].2, measured[2].2) {
        println!("  added by targets and both controllers: {:+.3} ms per frame", with - base);
    }
    controllers.finish();
    if probe < PROBES.len() {
        return Err(format!("only {probe} of {} captures were taken", PROBES.len()).into());
    }
    Ok(())
}

/// One line of a poses file: the frame, the head's pitch and roll, both controllers.
#[derive(Debug, Clone, PartialEq)]
struct PoseLine {
    frame: String,
    t: f64,
    pitch_deg: f32,
    roll_deg: f32,
    /// Per hand: tracked, position and orientation relative to the head (heading removed).
    hands: [(bool, Vec3, Quat); 2],
}

/// Parses a poses file of `hmd-tool controller-live --poses`.
fn parse_poses(text: &str) -> Result<Vec<PoseLine>, String> {
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() != 4 + 16 {
            return Err(format!("line {}: expected 20 fields, found {}", n + 1, f.len()));
        }
        let num = |i: usize| f[i].parse::<f32>().map_err(|_| format!("line {}: bad number {}", n + 1, f[i]));
        let hand = |k: usize| -> Result<(bool, Vec3, Quat), String> {
            let b = 4 + 8 * k;
            Ok((
                f[b] == "1",
                Vec3::new(num(b + 1)?, num(b + 2)?, num(b + 3)?),
                Quat::from_xyzw(num(b + 5)?, num(b + 6)?, num(b + 7)?, num(b + 4)?).normalize(),
            ))
        };
        out.push(PoseLine {
            frame: f[0].to_string(),
            t: f64::from(num(1)?),
            pitch_deg: num(2)?,
            roll_deg: num(3)?,
            hands: [hand(0)?, hand(1)?],
        });
    }
    Ok(out)
}

/// `--selftest-offscreen DIR --controller-poses FILE`: draws each line's controller
/// poses (relative to the head, as the demo drew them) with the scene, offscreen, both eye
/// images side by side into `DIR/pose-FRAME.ppm`. Nothing of the headset is opened.
pub fn draw_poses(profile: &HeadsetProfile, dir: &Path, poses: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let text = std::fs::read_to_string(poses).map_err(|e| format!("{}: {e}", poses.display()))?;
    let lines = parse_poses(&text)?;
    std::fs::create_dir_all(dir)?;
    let optics = stored_optics(profile)?;
    let gpu = open_gpu()?;
    let mut scene = Scene::new(&gpu.device, FORMAT);
    let eyes = targets(&gpu.device);
    let colliders = crate::scene::colliders();
    for line in &lines {
        let orientation = Quat::from_euler(EulerRot::YXZ, 0.0, line.pitch_deg.to_radians(), line.roll_deg.to_radians());
        let head = head_pose(orientation, Vec3::ZERO);
        let mut list = Vec::new();
        for (i, hand) in [Hand::Left, Hand::Right].into_iter().enumerate() {
            let (tracked, p, q) = line.hands[i];
            let view = codebrix_hmd_tracking::controllers::ControllerView {
                hand,
                phase: codebrix_hmd_tracking::controllers::ControllerPhase::Tracking,
                found_at: Instant::now(),
                pose: Some(codebrix_hmd_core::ControllerPose { orientation: q, position: head.position + p, position_tracked: tracked, angular_velocity: Vec3::ZERO }),
                heading: codebrix_hmd_tracking::controllers::HeadingAlignment::Optical,
                aligned_at: None,
                input: Some(ControllerInput::default()),
                battery: None,
                sample_rate_hz: 200.0,
                samples: 0,
                ghost: None,
                tap_ready: false,
            };
            let (origin, dir) = ray(head.position + p, q);
            let hit = crate::controller_model::cast(origin, dir, &colliders);
            crate::controller_model::controller_instances(&view, hit.as_ref(), crate::controller_model::DEFAULT_RING_RADIUS, 0.0, &mut list);
        }
        scene.set_interaction(&gpu.queue, &list);
        let views = eye_views(&optics, &head);
        let commands = scene.render_to(&gpu.device, &gpu.queue, EYE_SIZE, [&eyes.views[0], &eyes.views[1]], &views, |_| None);
        gpu.queue.submit([commands]);
        let path = dir.join(format!("pose-{}.ppm", line.frame));
        capture(&gpu, &eyes, &path)?;
        let describe = |k: usize| {
            let (tracked, p, _) = line.hands[k];
            format!("{} {:+.2} right {:+.2} up {:+.2} ahead{}", if k == 0 { "left" } else { "right" }, p.x, p.y, -p.z, if tracked { "" } else { " (stand-in)" })
        };
        println!(
            "{} (t {:.1} s, head pitch {:+.0} deg): {}; {} (m from the head)",
            path.display(),
            line.t,
            line.pitch_deg,
            describe(0),
            describe(1)
        );
    }
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aiming_puts_the_ray_through_the_target() {
        let head = head_pose(head_orientation(5.0), Vec3::ZERO);
        for (hand, target) in [(Hand::Left, 0), (Hand::Right, 2)] {
            let (yaw, pitch) = aim(hand, &head, target_centre(target));
            let q = Quat::from_euler(EulerRot::YXZ, yaw.to_radians(), pitch.to_radians(), 0.0);
            let (origin, dir) = ray(codebrix_hmd_core::PlaceholderPosition::default().position(Some(hand), &head, q), q);
            let to = target_centre(target) - origin;
            let miss = (to - dir * to.dot(dir)).length();
            assert!(miss < 0.005, "{hand:?} misses by {miss} m");
        }
    }

    #[test]
    fn pose_files_are_parsed() {
        let text = "# comment\n2211 24.567 -18.5 1.2 1 -0.16 -0.19 -0.27 1 0 0 0 0 0.12 -0.22 -0.32 0.7071 0.7071 0 0\n";
        let lines = parse_poses(text).unwrap();
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].frame, "2211");
        assert!(lines[0].hands[0].0 && !lines[0].hands[1].0);
        assert!((lines[0].hands[1].2.angle_between(Quat::from_rotation_x(std::f32::consts::FRAC_PI_2))).abs() < 1e-3);
        assert!(parse_poses("1 2 3").is_err());
    }

    #[test]
    fn probes_are_in_order_within_the_script() {
        assert!(PROBES.windows(2).all(|w| w[0].at < w[1].at));
        assert!(PROBES.last().unwrap().at < SCRIPT_SECONDS);
        assert!((head_yaw_degrees(14.2) - 60.0).abs() < 1e-3 && head_yaw_degrees(12.0) == 0.0);
    }
}
