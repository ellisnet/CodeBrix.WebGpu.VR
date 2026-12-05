//! Live output: the audio thread, which owns the server connection and the
//! mixer, renders exactly what the server asks for, and survives the
//! headset or the server going away.
//!
//! The server clocks the stream: it sends a request for N bytes whenever its
//! queue for the stream falls below the target, and the thread answers with
//! N freshly rendered bytes. Rendering a request (taking the application's commands
//! from the queue, mixing, converting to bytes, writing to the socket)
//! allocates nothing and takes no locks. Every 250 ms the thread also asks
//! for the stream's timing to report the latency.

pub(crate) mod pulse;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Receiver;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use pulseaudio::protocol::{self, Command, DESCRIPTOR_SIZE};

use crate::api::{
    AudioError, OutputConfig, OutputState, OutputTarget, SAMPLE_RATE, SinkDescription,
};
use crate::engine::{Command as EngineCommand, Shared, drain};
use crate::mixer::Mixer;
use crate::ring::TeeWriter;
use pulse::{Conn, FRAME_BYTES, Incoming, choose_sink};

/// Largest number of frames rendered at once (larger requests are answered
/// in several pieces).
const CHUNK_FRAMES: usize = 4096;
/// Sequence numbers of the periodic queries (outside the range used by
/// [`Conn::send`]).
const SEQ_LATENCY: u32 = 0x8000_0001;
const SEQ_SINKS: u32 = 0x8000_0002;

/// Lists the sinks of the sound server found the usual way (see
/// [`OutputConfig::server_socket`]), marking the headset's headphones and
/// the default sink.
pub fn list_sinks() -> Result<Vec<SinkDescription>, AudioError> {
    list_sinks_at(None)
}

/// Like [`list_sinks`], for the server at `server` (a socket path).
pub fn list_sinks_at(server: Option<&Path>) -> Result<Vec<SinkDescription>, AudioError> {
    let mut c = Conn::connect(server, "codebrix-hmd-audio sink list")?;
    c.sinks()
}

struct Stream {
    conn: Conn,
    channel: u32,
    index: u32,
    requested: usize,
    sink: String,
    on_headset: bool,
}

fn open_stream(cfg: &OutputConfig, shared: &Shared) -> Result<Stream, AudioError> {
    let mut conn = Conn::connect(cfg.server_socket.as_deref(), &cfg.application_name)?;
    let (sink, on_headset) = choose_sink(&mut conn, &cfg.target)?;
    let reply = conn.create_playback(
        &sink,
        cfg.latency_ms,
        cfg.stream_volume,
        &cfg.application_name,
    )?;
    let bytes_to_us = |b: u32| (b as f64 / FRAME_BYTES as f64 / SAMPLE_RATE as f64 * 1e6) as u32;
    shared.target_queue_us.store(
        bytes_to_us(reply.buffer_attr.target_length),
        Ordering::Relaxed,
    );
    if let Ok(mut g) = shared.sink_name.lock() {
        *g = Some(sink.clone());
    }
    Ok(Stream {
        conn,
        channel: reply.channel,
        index: reply.stream_index,
        requested: reply.requested_bytes as usize,
        sink,
        on_headset,
    })
}

/// Opens the stream (so that errors reach the caller) and starts the audio
/// thread.
pub(crate) fn start(
    cfg: OutputConfig,
    mixer: Mixer,
    rx: Receiver<EngineCommand>,
    shared: Arc<Shared>,
    tee: Option<TeeWriter>,
) -> Result<JoinHandle<()>, AudioError> {
    let stream = open_stream(&cfg, &shared)?;
    // Thread names stay within Linux's 15 bytes (the kernel keeps no more).
    let handle = std::thread::Builder::new()
        .name("hmd-audio".into())
        .spawn(move || {
            let mut t = AudioThread {
                cfg,
                mixer,
                rx,
                shared,
                tee,
                f32buf: vec![0.0; CHUNK_FRAMES * 2],
                bytes: vec![0u8; DESCRIPTOR_SIZE + CHUNK_FRAMES * FRAME_BYTES],
                load_render: Duration::ZERO,
                load_frames: 0,
            };
            t.run(Some(stream));
        })
        .map_err(AudioError::Io)?;
    Ok(handle)
}

/// Why a stream ended.
enum Ended {
    Stop,
    Lost(OutputState),
    HeadsetBack,
}

struct AudioThread {
    cfg: OutputConfig,
    mixer: Mixer,
    rx: Receiver<EngineCommand>,
    shared: Arc<Shared>,
    tee: Option<TeeWriter>,
    f32buf: Vec<f32>,
    bytes: Vec<u8>,
    load_render: Duration,
    load_frames: usize,
}

impl AudioThread {
    fn stop(&self) -> bool {
        self.shared.stop.load(Ordering::Relaxed)
    }

    fn run(&mut self, mut first: Option<Stream>) {
        let mut retry_at = Instant::now();
        loop {
            if self.stop() {
                break;
            }
            let stream = match first.take() {
                Some(s) => Some(s),
                None if Instant::now() >= retry_at => match open_stream(&self.cfg, &self.shared) {
                    Ok(s) => {
                        self.shared.reconnects.fetch_add(1, Ordering::Relaxed);
                        Some(s)
                    }
                    Err(e) => {
                        let state = match e {
                            AudioError::HeadsetNotFound { .. } | AudioError::SinkNotFound(_) => {
                                OutputState::HeadsetAbsent
                            }
                            _ => OutputState::ServerUnavailable,
                        };
                        self.shared.set_state(state);
                        retry_at = Instant::now() + Duration::from_secs(1);
                        None
                    }
                },
                None => None,
            };
            match stream {
                Some(s) => {
                    self.shared.set_state(OutputState::Playing);
                    match self.play(s) {
                        Ended::Stop => break,
                        Ended::Lost(state) => {
                            self.shared.set_state(state);
                            if let Ok(mut g) = self.shared.sink_name.lock() {
                                *g = None;
                            }
                            retry_at = Instant::now() + Duration::from_millis(500);
                        }
                        Ended::HeadsetBack => retry_at = Instant::now(),
                    }
                }
                None => self.run_without_output(retry_at),
            }
        }
        self.shared.set_state(OutputState::Stopped);
    }

    /// Keeps the mixer running in time with the wall clock (in 5 ms steps)
    /// while there is no stream, until `until` or a stop.
    fn run_without_output(&mut self, until: Instant) {
        let step = SAMPLE_RATE as usize / 200;
        let mut next = Instant::now();
        while Instant::now() < until && !self.stop() {
            drain(&mut self.mixer, &self.rx);
            self.mixer
                .render(&mut self.f32buf[..step * 2], &self.shared);
            self.shared.frames.fetch_add(step as u64, Ordering::Relaxed);
            next += Duration::from_millis(5);
            if let Some(d) = next.checked_duration_since(Instant::now()) {
                std::thread::sleep(d);
            }
        }
    }

    /// Renders `bytes` bytes and sends them.
    fn feed(&mut self, s: &mut Stream, bytes: usize) -> Result<(), AudioError> {
        let mut frames = bytes / FRAME_BYTES;
        while frames > 0 {
            let n = frames.min(CHUNK_FRAMES);
            drain(&mut self.mixer, &self.rx);
            let t0 = Instant::now();
            let buf = &mut self.f32buf[..n * 2];
            self.mixer.render(buf, &self.shared);
            for (i, x) in buf.iter().enumerate() {
                let o = DESCRIPTOR_SIZE + i * 4;
                self.bytes[o..o + 4].copy_from_slice(&x.to_le_bytes());
            }
            let dt = t0.elapsed();
            if let Some(tee) = &self.tee {
                tee.write(buf);
            }
            s.conn.send_memblock(
                s.channel,
                &mut self.bytes[..DESCRIPTOR_SIZE + n * FRAME_BYTES],
            )?;
            self.account(n, dt);
            frames -= n;
        }
        Ok(())
    }

    fn account(&mut self, frames: usize, dt: Duration) {
        let sh = &self.shared;
        sh.frames.fetch_add(frames as u64, Ordering::Relaxed);
        let us = dt.as_micros().min(u32::MAX as u128) as u32;
        sh.render_max_us.fetch_max(us, Ordering::Relaxed);
        self.load_render += dt;
        self.load_frames += frames;
        if self.load_frames >= SAMPLE_RATE as usize {
            let audio = self.load_frames as f64 / SAMPLE_RATE as f64;
            let load = self.load_render.as_secs_f64() / audio;
            sh.cpu_load_milli
                .store((load * 1000.0).round() as u32, Ordering::Relaxed);
            self.load_render = Duration::ZERO;
            self.load_frames = 0;
        }
    }

    fn play(&mut self, mut s: Stream) -> Ended {
        let fallback = self.cfg.target == OutputTarget::HeadsetOrDefault && !s.on_headset;
        let first = s.requested;
        if let Err(e) = self.feed(&mut s, first) {
            return Ended::Lost(lost_state(&e));
        }
        let mut next_latency = Instant::now();
        let mut next_sinks = Instant::now() + Duration::from_secs(2);
        loop {
            if self.stop() {
                s.conn.delete_playback(s.channel);
                return Ended::Stop;
            }
            let now = Instant::now();
            if now >= next_latency {
                next_latency = now + Duration::from_millis(250);
                let q = Command::GetPlaybackLatency(protocol::LatencyParams {
                    channel: s.channel,
                    now: std::time::SystemTime::now(),
                });
                if let Err(e) = s.conn.send_quick(SEQ_LATENCY, &q) {
                    return Ended::Lost(lost_state(&e));
                }
            }
            if fallback && now >= next_sinks {
                next_sinks = now + Duration::from_secs(2);
                if let Err(e) = s.conn.send_quick(SEQ_SINKS, &Command::GetSinkInfoList) {
                    return Ended::Lost(lost_state(&e));
                }
            }
            let msg = match s.conn.read(true) {
                Ok(m) => m,
                Err(e) => return Ended::Lost(lost_state(&e)),
            };
            let Some(Incoming::Command { seq, cmd, offset }) = msg else {
                continue;
            };
            match cmd {
                Command::Request(r) if r.channel == s.channel => {
                    if let Err(e) = self.feed(&mut s, r.length as usize) {
                        return Ended::Lost(lost_state(&e));
                    }
                }
                Command::Underflow(u) if u.channel == s.channel => {
                    self.shared.underruns.fetch_add(1, Ordering::Relaxed);
                }
                Command::Reply if seq == SEQ_LATENCY => {
                    if let Ok(t) = s.conn.parse_reply::<protocol::PlaybackLatency>(offset) {
                        let queued_bytes = (t.write_offset - t.read_offset).max(0) as f64;
                        let queued_us =
                            queued_bytes / FRAME_BYTES as f64 / SAMPLE_RATE as f64 * 1e6;
                        let sink_us = t.sink_usec as f64;
                        let sh = &self.shared;
                        sh.queued_us.store(queued_us as u32, Ordering::Relaxed);
                        sh.sink_latency_us.store(sink_us as u32, Ordering::Relaxed);
                        sh.latency_us
                            .store((queued_us + sink_us) as u32, Ordering::Relaxed);
                    }
                }
                Command::Reply if seq == SEQ_SINKS => {
                    if let Ok(list) = s.conn.parse_reply::<protocol::SinkInfoList>(offset)
                        && list.iter().any(|si| pulse::is_headset(&si.props))
                    {
                        s.conn.delete_playback(s.channel);
                        return Ended::HeadsetBack;
                    }
                }
                Command::PlaybackStreamKilled(ch) if ch == s.channel => {
                    // The sink went away (headset unplugged) or someone
                    // removed the stream.
                    return Ended::Lost(OutputState::HeadsetAbsent);
                }
                Command::PlaybackStreamMoved(m) if m.stream_index == s.index => {
                    // Not expected (the stream asks not to be moved), but if
                    // the server moves it anyway, never follow it away from
                    // the requested sink: drop the stream and look again.
                    let to = m.device_name.to_string_lossy();
                    if to != s.sink.as_str() {
                        s.conn.delete_playback(s.channel);
                        return Ended::Lost(OutputState::HeadsetAbsent);
                    }
                }
                _ => {}
            }
        }
    }
}

fn lost_state(e: &AudioError) -> OutputState {
    match e {
        AudioError::HeadsetNotFound { .. } | AudioError::SinkNotFound(_) => {
            OutputState::HeadsetAbsent
        }
        _ => OutputState::ServerUnavailable,
    }
}

/// Records what a sink plays, from its monitor source, on a thread of its
/// own (for verifying that sound reached the right sink and channels).
#[derive(Debug)]
pub struct MonitorCapture {
    stop: Arc<std::sync::atomic::AtomicBool>,
    thread: Option<JoinHandle<Result<Vec<f32>, AudioError>>>,
}

impl MonitorCapture {
    /// Starts recording the monitor of the sink named `sink` (32-bit float
    /// stereo at 48 kHz). Only reads; changes nothing on the server.
    pub fn start(sink: &str, server: Option<PathBuf>) -> Result<MonitorCapture, AudioError> {
        let mut conn = Conn::connect(server.as_deref(), "codebrix-hmd-audio monitor capture")?;
        let sinks = conn.sinks()?;
        let monitor = sinks
            .iter()
            .find(|s| s.name == sink)
            .and_then(|s| s.monitor_source.clone())
            .ok_or_else(|| AudioError::SinkNotFound(format!("{sink} (or its monitor)")))?;
        let reply = conn.create_record(&monitor)?;
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop2 = stop.clone();
        // At most 15 bytes, as every thread name here (the kernel keeps no more).
        let thread = std::thread::Builder::new()
            .name("hmd-audio-cap".into())
            .spawn(move || {
                let mut out = Vec::new();
                let result = loop {
                    if stop2.load(Ordering::Relaxed) {
                        break Ok(());
                    }
                    match conn.read(true) {
                        Ok(Some(Incoming::Memblock { channel })) if channel == reply.channel => {
                            out.extend(
                                conn.payload
                                    .as_chunks::<4>()
                                    .0
                                    .iter()
                                    .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])),
                            );
                        }
                        Ok(_) => {}
                        Err(e) => break Err(e),
                    }
                };
                conn.delete_record(reply.channel);
                result.map(|()| out)
            })
            .map_err(AudioError::Io)?;
        Ok(MonitorCapture {
            stop,
            thread: Some(thread),
        })
    }

    /// Stops and returns the interleaved stereo samples recorded.
    pub fn finish(mut self) -> Result<Vec<f32>, AudioError> {
        self.stop.store(true, Ordering::Relaxed);
        match self.thread.take().map(|t| t.join()) {
            Some(Ok(r)) => r,
            _ => Err(AudioError::Protocol("capture thread failed".into())),
        }
    }
}

impl Drop for MonitorCapture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
