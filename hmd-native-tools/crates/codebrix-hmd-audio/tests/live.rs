//! Tests against the real sound server and the headset's headphones. They
//! play short, quiet test sounds through the headset, so they are ignored by
//! default; run them with
//!
//! ```text
//! cargo test --release -p codebrix-hmd-audio --test live -- --ignored --test-threads=1
//! ```
//!
//! They change nothing on the server except this program's own streams.

use std::ffi::CString;
use std::io::{BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use glam::Vec3;
use codebrix_hmd_audio::analysis::{rms, split_stereo};
use codebrix_hmd_audio::{
    AudioEngine, Bus, MonitorCapture, OneShot, OutputConfig, OutputState, Placement, Species,
    Variation, Voice, list_sinks,
};
use pulseaudio::protocol;

fn config(name: &str) -> OutputConfig {
    OutputConfig {
        application_name: name.to_string(),
        ..OutputConfig::default()
    }
}

fn wait_for(engine: &AudioEngine, state: OutputState, within: Duration) -> bool {
    let t0 = Instant::now();
    while t0.elapsed() < within {
        if engine.stats().state == state {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

#[test]
#[ignore = "plays through the headset"]
fn live_tones_reach_the_headset_on_the_right_channels() {
    let sinks = list_sinks().expect("server");
    let headset = sinks
        .iter()
        .find(|s| s.is_headset)
        .expect("headset connected");
    assert!(
        !headset.is_default,
        "the headset must not be the default sink"
    );
    let engine = AudioEngine::open(config("codebrix-hmd-audio live test")).expect("open");
    engine.set_volume(Bus::Master, 0.5);
    let cap = MonitorCapture::start(&headset.name, None).expect("monitor");
    std::thread::sleep(Duration::from_millis(300));
    let tone = OneShot::TestTone {
        frequency_hz: 700.0,
        seconds: 0.8,
    };
    engine.play(tone, Placement::HeadLocked { pan: -1.0 });
    std::thread::sleep(Duration::from_millis(1200));
    engine.play(tone, Placement::HeadLocked { pan: 1.0 });
    std::thread::sleep(Duration::from_millis(1200));
    let stats = engine.stats();
    engine.close();
    let rec = cap.finish().expect("capture");
    let (l, r) = split_stereo(&rec);
    // Locate the two tones by energy in 10 ms frames.
    let lev: Vec<(f32, f32)> = l
        .chunks(480)
        .zip(r.chunks(480))
        .map(|(a, b)| (rms(a), rms(b)))
        .collect();
    let left_frames = lev.iter().filter(|(a, b)| *a > 0.01 && *b < 1e-4).count();
    let right_frames = lev.iter().filter(|(a, b)| *b > 0.01 && *a < 1e-4).count();
    println!("frames with sound only left {left_frames}, only right {right_frames}; {stats:?}");
    assert!(left_frames > 50 && right_frames > 50);
    // The left tone comes first.
    let first_left = lev
        .iter()
        .position(|(a, b)| *a > 0.01 && *b < 1e-4)
        .unwrap();
    let first_right = lev
        .iter()
        .position(|(a, b)| *b > 0.01 && *a < 1e-4)
        .unwrap();
    assert!(first_left < first_right);
    assert_eq!(stats.underruns, 0);
    assert!(stats.sink_name.as_deref() == Some(headset.name.as_str()));
    assert!(
        stats.latency_ms > 5.0 && stats.latency_ms < 40.0,
        "{}",
        stats.latency_ms
    );
}

#[test]
#[ignore = "plays through the headset"]
fn live_busy_scene_runs_without_underruns() {
    let engine = AudioEngine::open(config("codebrix-hmd-audio load test")).expect("open");
    engine.set_volume(Bus::Master, 0.3);
    engine.set_ambience(codebrix_hmd_audio::Ambience::Forest);
    for i in 0..20 {
        let sp = Species::ALL[i % 5];
        let a = i as f32 * 0.7;
        engine.create_emitter(
            Voice::Animal(sp),
            Vec3::new(8.0 * a.sin(), 0.0, -8.0 * a.cos()),
            Variation::from_seed(i as u64),
        );
    }
    engine.create_emitter(Voice::Avian, Vec3::new(0.0, 6.0, -3.0), Variation::NONE);
    let t0 = Instant::now();
    let mut k = 0u32;
    while t0.elapsed() < Duration::from_secs(10) {
        let yaw = k as f32 * 0.01;
        engine.set_listener_pose(codebrix_hmd_audio::ListenerPose::new(
            Vec3::ZERO,
            glam::Quat::from_rotation_y(yaw),
        ));
        k += 1;
        std::thread::sleep(Duration::from_micros(11_111));
    }
    let s = engine.stats();
    println!("{s:?}");
    engine.close();
    assert_eq!(s.underruns, 0);
    assert_eq!(s.dropped_commands, 0);
    assert!(s.cpu_load < 0.25, "{}", s.cpu_load);
}

/// A second client connection, for killing our own stream.
fn raw_connect() -> (BufReader<UnixStream>, u16) {
    let path = pulseaudio::socket_path_from_env().expect("socket");
    let mut sock = BufReader::new(UnixStream::connect(path).expect("connect"));
    let cookie = pulseaudio::cookie_path_from_env()
        .and_then(|p| std::fs::read(p).ok())
        .unwrap_or_default();
    protocol::write_command_message(
        sock.get_mut(),
        0,
        &protocol::Command::Auth(protocol::AuthParams {
            version: protocol::MAX_VERSION,
            supports_shm: false,
            supports_memfd: false,
            cookie,
        }),
        protocol::MAX_VERSION,
    )
    .unwrap();
    let (_, auth) =
        protocol::read_reply_message::<protocol::AuthReply>(&mut sock, protocol::MAX_VERSION)
            .unwrap();
    let v = protocol::MAX_VERSION.min(auth.version);
    let mut props = protocol::Props::new();
    props.set(
        protocol::Prop::ApplicationName,
        CString::new("codebrix-hmd-audio test helper").unwrap(),
    );
    protocol::write_command_message(
        sock.get_mut(),
        1,
        &protocol::Command::SetClientName(props),
        v,
    )
    .unwrap();
    let _ = protocol::read_reply_message::<protocol::SetClientNameReply>(&mut sock, v).unwrap();
    (sock, v)
}

#[test]
#[ignore = "plays through the headset"]
fn live_stream_is_recreated_after_the_server_kills_it() {
    let engine = AudioEngine::open(config("codebrix-hmd-audio kill test")).expect("open");
    engine.set_volume(Bus::Master, 0.3);
    engine.create_emitter(Voice::TestNoise, Vec3::new(0.0, 0.0, -2.0), Variation::NONE);
    std::thread::sleep(Duration::from_millis(800));
    let (mut sock, v) = raw_connect();
    protocol::write_command_message(
        sock.get_mut(),
        2,
        &protocol::Command::GetSinkInputInfoList,
        v,
    )
    .unwrap();
    let (_, inputs) =
        protocol::read_reply_message::<protocol::SinkInputInfoList>(&mut sock, v).unwrap();
    let ours = inputs
        .iter()
        .find(|i| i.name.to_string_lossy() == "codebrix-hmd-audio kill test audio")
        .expect("our stream");
    protocol::write_command_message(
        sock.get_mut(),
        3,
        &protocol::Command::KillSinkInput(ours.index),
        v,
    )
    .unwrap();
    let _ = protocol::read_ack_message(&mut sock);
    // The engine notices, keeps time, and creates a new stream.
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(5) && engine.stats().reconnects == 0 {
        std::thread::sleep(Duration::from_millis(50));
    }
    let recovered_after = t0.elapsed();
    assert!(wait_for(
        &engine,
        OutputState::Playing,
        Duration::from_secs(2)
    ));
    std::thread::sleep(Duration::from_millis(500));
    let s = engine.stats();
    println!("recovered after {recovered_after:?}: {s:?}");
    engine.close();
    assert_eq!(s.reconnects, 1);
    assert!(s.sink_name.is_some_and(|n| n.contains("usb")));
}

/// A socket proxy between the engine and the server that can cut all
/// connections and refuse new ones for a while (like a server restart).
struct Proxy {
    path: PathBuf,
    cut: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    conns: Arc<Mutex<Vec<UnixStream>>>,
}

impl Proxy {
    fn start() -> Proxy {
        let path =
            std::env::temp_dir().join(format!("hmd-audio-proxy-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).expect("bind");
        listener.set_nonblocking(true).unwrap();
        let cut = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let conns: Arc<Mutex<Vec<UnixStream>>> = Arc::new(Mutex::new(Vec::new()));
        let server = pulseaudio::socket_path_from_env().expect("server socket");
        let (cut2, stop2, conns2) = (cut.clone(), stop.clone(), conns.clone());
        std::thread::spawn(move || {
            while !stop2.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((client, _)) => {
                        if cut2.load(Ordering::Relaxed) {
                            drop(client);
                            continue;
                        }
                        client.set_nonblocking(false).unwrap();
                        let upstream = UnixStream::connect(&server).expect("server");
                        let pairs = [
                            (client.try_clone().unwrap(), upstream.try_clone().unwrap()),
                            (upstream.try_clone().unwrap(), client.try_clone().unwrap()),
                        ];
                        conns2.lock().unwrap().extend([client, upstream]);
                        for (mut from, mut to) in pairs {
                            std::thread::spawn(move || {
                                let mut buf = [0u8; 16384];
                                loop {
                                    match from.read(&mut buf) {
                                        Ok(0) | Err(_) => break,
                                        Ok(n) => {
                                            if to.write_all(&buf[..n]).is_err() {
                                                break;
                                            }
                                        }
                                    }
                                }
                                let _ = to.shutdown(std::net::Shutdown::Both);
                            });
                        }
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(10)),
                }
            }
        });
        Proxy {
            path,
            cut,
            stop,
            conns,
        }
    }

    /// Cuts every connection and refuses new ones until [`Proxy::restore`].
    fn cut(&self) {
        self.cut.store(true, Ordering::Relaxed);
        for c in self.conns.lock().unwrap().drain(..) {
            let _ = c.shutdown(std::net::Shutdown::Both);
        }
    }

    fn restore(&self) {
        self.cut.store(false, Ordering::Relaxed);
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.cut();
        let _ = std::fs::remove_file(&self.path);
    }
}

#[test]
#[ignore = "plays through the headset"]
fn live_engine_recovers_when_the_server_goes_away_and_returns() {
    let proxy = Proxy::start();
    let engine = AudioEngine::open(OutputConfig {
        server_socket: Some(proxy.path.clone()),
        ..config("codebrix-hmd-audio restart test")
    })
    .expect("open through the proxy");
    engine.set_volume(Bus::Master, 0.3);
    engine.create_emitter(
        Voice::Animal(Species::Fox),
        Vec3::new(1.0, 0.0, -2.0),
        Variation::NONE,
    );
    std::thread::sleep(Duration::from_millis(800));
    let before = engine.stats().frames_rendered;
    proxy.cut();
    assert!(wait_for(
        &engine,
        OutputState::ServerUnavailable,
        Duration::from_secs(2)
    ));
    // The engine keeps running in time while the server is away.
    std::thread::sleep(Duration::from_millis(1500));
    let during = engine.stats();
    assert_eq!(during.state, OutputState::ServerUnavailable);
    let advanced = (during.frames_rendered - before) as f32 / 48_000.0;
    proxy.restore();
    assert!(wait_for(
        &engine,
        OutputState::Playing,
        Duration::from_secs(4)
    ));
    std::thread::sleep(Duration::from_millis(600));
    let after = engine.stats();
    println!("advanced {advanced:.2} s while away; after: {after:?}");
    engine.close();
    assert!(advanced > 1.2, "{advanced}");
    assert_eq!(after.reconnects, 1);
    assert_eq!(after.state, OutputState::Playing);
}

#[test]
#[ignore = "talks to the server"]
fn live_missing_sink_is_a_clear_error() {
    let r = AudioEngine::open(OutputConfig {
        target: codebrix_hmd_audio::OutputTarget::Sink("no-such-sink".into()),
        ..config("codebrix-hmd-audio error test")
    });
    match r {
        Err(e) => {
            println!("{e}");
            assert!(e.to_string().contains("no-such-sink"));
        }
        Ok(_) => panic!("opened a sink that does not exist"),
    }
}
