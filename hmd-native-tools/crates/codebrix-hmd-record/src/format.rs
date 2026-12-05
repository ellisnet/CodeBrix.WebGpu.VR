//! The binary layout of `stream.bin` (described in the crate documentation):
//! encoding and decoding of records.

use std::sync::Arc;

use codebrix_hmd_core::glam::Vec3;
use codebrix_hmd_core::{CameraFrame, CameraFrameKind, HmdError, HmdResult, ImuSample};
use codebrix_hmd_wmr::camera::auto_exposure::{AutoExposureState, ExposureSettings};

use crate::codec;
use crate::crc32::crc32;
use crate::event::{
    ExposureChange, FrameSet, ImuPacket, ImuRecord, Loss, LossKind, Note, RawImuSample, SensorEvent,
};

/// First bytes of `stream.bin`.
pub const FILE_MAGIC: [u8; 8] = *b"HMDREC\r\n";
/// Format version written by this crate.
pub const FORMAT_VERSION: u32 = 1;
/// Size of the file header: magic, version, flags.
pub const FILE_HEADER_SIZE: usize = 16;
/// First bytes of every record.
pub const RECORD_MAGIC: [u8; 4] = *b"HREC";
/// Size of a record header.
pub const RECORD_HEADER_SIZE: usize = 24;
/// Largest payload accepted when reading (a frame of all cameras, raw, with
/// room to spare).
pub const MAX_PAYLOAD: usize = 64 << 20;

/// Record kinds.
pub mod kind {
    /// A motion sensor report.
    pub const IMU: u8 = 1;
    /// Camera frames of one moment.
    pub const FRAMES: u8 = 2;
    /// Exposure settings changed.
    pub const EXPOSURE: u8 = 3;
    /// Something was lost.
    pub const LOSS: u8 = 4;
    /// Free text.
    pub const NOTE: u8 = 5;
    /// Clean end of the stream.
    pub const END: u8 = 15;
}

/// How the pixels of a frame record are stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageEncoding {
    /// Verbatim.
    Raw,
    /// The lossless codec of [`crate::codec`], metadata row verbatim.
    Rice1,
}

impl ImageEncoding {
    /// Number used in records.
    pub fn code(self) -> u8 {
        match self {
            ImageEncoding::Raw => 0,
            ImageEncoding::Rice1 => 1,
        }
    }

    /// The encoding with number `code`.
    pub fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(ImageEncoding::Raw),
            1 => Some(ImageEncoding::Rice1),
            _ => None,
        }
    }

    /// Name used in the header.
    pub fn name(self) -> &'static str {
        match self {
            ImageEncoding::Raw => "raw",
            ImageEncoding::Rice1 => "rice1",
        }
    }

    /// The encoding called `name`.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "raw" => Some(ImageEncoding::Raw),
            "rice1" => Some(ImageEncoding::Rice1),
            _ => None,
        }
    }
}

/// What to do with the pixels when encoding a frame record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageMode {
    /// Store them with this encoding.
    Store(ImageEncoding),
    /// Leave them out (only their CRC is written): for digests.
    CrcOnly,
}

fn state_code(state: AutoExposureState) -> u8 {
    match state {
        AutoExposureState::Starting => 0,
        AutoExposureState::Settled => 1,
        AutoExposureState::Adjusting => 2,
        AutoExposureState::AtMaximum => 3,
        AutoExposureState::AtMinimum => 4,
    }
}

fn state_from_code(code: u8) -> Option<AutoExposureState> {
    Some(match code {
        0 => AutoExposureState::Starting,
        1 => AutoExposureState::Settled,
        2 => AutoExposureState::Adjusting,
        3 => AutoExposureState::AtMaximum,
        4 => AutoExposureState::AtMinimum,
        _ => return None,
    })
}

fn kind_code(kind: CameraFrameKind) -> u8 {
    match kind {
        CameraFrameKind::RoomTracking => 0,
        CameraFrameKind::ControllerTracking => 1,
    }
}

fn kind_from_code(code: u8) -> Option<CameraFrameKind> {
    match code {
        0 => Some(CameraFrameKind::RoomTracking),
        1 => Some(CameraFrameKind::ControllerTracking),
        _ => None,
    }
}

/// Little-endian writing helpers.
trait Put {
    fn u8(&mut self, v: u8);
    fn u16(&mut self, v: u16);
    fn u32(&mut self, v: u32);
    fn u64(&mut self, v: u64);
    fn f32(&mut self, v: f32);
    fn f64(&mut self, v: f64);
    fn vec3(&mut self, v: Vec3);
}

impl Put for Vec<u8> {
    fn u8(&mut self, v: u8) {
        self.push(v);
    }
    fn u16(&mut self, v: u16) {
        self.extend_from_slice(&v.to_le_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.extend_from_slice(&v.to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.extend_from_slice(&v.to_le_bytes());
    }
    fn f32(&mut self, v: f32) {
        self.extend_from_slice(&v.to_bits().to_le_bytes());
    }
    fn f64(&mut self, v: f64) {
        self.extend_from_slice(&v.to_bits().to_le_bytes());
    }
    fn vec3(&mut self, v: Vec3) {
        self.f32(v.x);
        self.f32(v.y);
        self.f32(v.z);
    }
}

/// Little-endian reader with bounds checks.
struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

fn bad(what: &str) -> HmdError {
    HmdError::Protocol(format!("recording: {what}"))
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }
    fn bytes(&mut self, n: usize) -> HmdResult<&'a [u8]> {
        let end = self
            .pos
            .checked_add(n)
            .filter(|&e| e <= self.data.len())
            .ok_or_else(|| bad("record shorter than its contents"))?;
        let out = &self.data[self.pos..end];
        self.pos = end;
        Ok(out)
    }
    fn array<const N: usize>(&mut self) -> HmdResult<[u8; N]> {
        Ok(self.bytes(N)?.try_into().expect("length checked"))
    }
    fn u8(&mut self) -> HmdResult<u8> {
        Ok(self.array::<1>()?[0])
    }
    fn u16(&mut self) -> HmdResult<u16> {
        Ok(u16::from_le_bytes(self.array()?))
    }
    fn i16(&mut self) -> HmdResult<i16> {
        Ok(i16::from_le_bytes(self.array()?))
    }
    fn u32(&mut self) -> HmdResult<u32> {
        Ok(u32::from_le_bytes(self.array()?))
    }
    fn i32(&mut self) -> HmdResult<i32> {
        Ok(i32::from_le_bytes(self.array()?))
    }
    fn u64(&mut self) -> HmdResult<u64> {
        Ok(u64::from_le_bytes(self.array()?))
    }
    fn f32(&mut self) -> HmdResult<f32> {
        Ok(f32::from_bits(self.u32()?))
    }
    fn f64(&mut self) -> HmdResult<f64> {
        Ok(f64::from_bits(self.u64()?))
    }
    fn vec3(&mut self) -> HmdResult<Vec3> {
        Ok(Vec3::new(self.f32()?, self.f32()?, self.f32()?))
    }
    fn done(&self) -> HmdResult<()> {
        if self.pos == self.data.len() {
            Ok(())
        } else {
            Err(bad("record longer than its contents"))
        }
    }
}

/// Sentinel for "no sensor-clock time".
const NO_TIME: u64 = u64::MAX;

/// The record kind of an event.
pub fn event_kind(event: &SensorEvent) -> u8 {
    match event {
        SensorEvent::Imu(_) => kind::IMU,
        SensorEvent::Frames(_) => kind::FRAMES,
        SensorEvent::Exposure(_) => kind::EXPOSURE,
        SensorEvent::Loss(_) => kind::LOSS,
        SensorEvent::Note(_) => kind::NOTE,
    }
}

/// Appends an event's payload to `out`. Returns the length of the part
/// before the stored pixels (all of it for other events), which is what
/// [`Digest`] covers.
pub fn encode_payload(event: &SensorEvent, mode: ImageMode, out: &mut Vec<u8>) -> HmdResult<usize> {
    let start = out.len();
    match event {
        SensorEvent::Imu(p) => {
            if p.report.len() > u16::MAX as usize || p.samples.len() > u8::MAX as usize {
                return Err(bad("motion sensor report too large"));
            }
            out.u16(p.report.len() as u16);
            out.extend_from_slice(&p.report);
            out.u8(p.samples.len() as u8);
            for s in &p.samples {
                out.u64(s.sample.timestamp_ns);
                out.vec3(s.sample.accel);
                out.vec3(s.sample.gyro);
                let r = &s.raw;
                out.u64(r.gyro_ticks);
                out.u64(r.accel_ticks);
                out.u64(r.video_ticks);
                out.u16(r.temperature);
                for axis in &r.gyro {
                    for &v in axis {
                        out.u16(v as u16);
                    }
                }
                for &v in &r.accel {
                    out.u32(v as u32);
                }
            }
        }
        SensorEvent::Frames(set) => {
            let (buffer, width, height) = set
                .combined()
                .ok_or_else(|| bad("the frames of a frame set do not share one buffer"))?;
            if set.frames.len() > u8::MAX as usize {
                return Err(bad("too many cameras"));
            }
            out.u64(set.sequence);
            out.u32(width as u32);
            out.u32(height as u32);
            let raw_rows = set
                .frames
                .iter()
                .map(|f| f.buffer_offset() / width)
                .min()
                .unwrap_or(0);
            out.u8(set.frames.len() as u8);
            out.u8(0);
            out.u16(raw_rows as u16);
            out.u32(crc32(buffer));
            for f in &set.frames {
                out.u32(f.camera as u32);
                out.u32(f.buffer_offset() as u32);
                out.u32(f.width);
                out.u32(f.height);
                out.u8(kind_code(f.kind));
                out.u8(0);
                out.u16(0);
                out.u32(f.gain);
                out.f32(f.exposure_us);
                out.u64(f.sequence);
                out.u64(f.host_arrival_ns);
                out.u64(f.host_exposure_midpoint_ns);
                out.u64(f.sensor_exposure_midpoint_ns.unwrap_or(NO_TIME));
            }
            let prefix = out.len() - start;
            if let ImageMode::Store(encoding) = mode {
                out.u8(encoding.code());
                let length_at = out.len();
                out.u32(0);
                match encoding {
                    ImageEncoding::Raw => out.extend_from_slice(buffer),
                    ImageEncoding::Rice1 => codec::encode(buffer, width, height, raw_rows, out),
                }
                let length = (out.len() - length_at - 4) as u32;
                out[length_at..length_at + 4].copy_from_slice(&length.to_le_bytes());
            }
            return Ok(prefix);
        }
        SensorEvent::Exposure(e) => {
            out.u16(e.settings.exposure_us);
            out.u8(e.settings.gain);
            out.u8(state_code(e.state));
            out.f64(e.brightness);
        }
        SensorEvent::Loss(l) => {
            out.u8(l.kind.code());
            out.u64(l.count);
        }
        SensorEvent::Note(n) => out.extend_from_slice(n.text.as_bytes()),
    }
    Ok(out.len() - start)
}

/// Decodes a payload of record kind `kind` delivered at `host_ns`. Returns
/// the event and, for frames, whether the decoded pixels match the CRC
/// stored with them.
pub fn decode_payload(kind: u8, host_ns: u64, payload: &[u8]) -> HmdResult<(SensorEvent, bool)> {
    let mut c = Cursor::new(payload);
    let mut image_ok = true;
    let event = match kind {
        kind::IMU => {
            let length = c.u16()? as usize;
            let report = c.bytes(length)?.to_vec();
            let count = c.u8()? as usize;
            let mut samples = Vec::with_capacity(count);
            for _ in 0..count {
                let timestamp_ns = c.u64()?;
                let accel = c.vec3()?;
                let gyro = c.vec3()?;
                let gyro_ticks = c.u64()?;
                let accel_ticks = c.u64()?;
                let video_ticks = c.u64()?;
                let temperature = c.u16()?;
                let mut raw_gyro = [[0i16; 8]; 3];
                for axis in &mut raw_gyro {
                    for v in axis.iter_mut() {
                        *v = c.i16()?;
                    }
                }
                let mut raw_accel = [0i32; 3];
                for v in &mut raw_accel {
                    *v = c.i32()?;
                }
                samples.push(ImuRecord {
                    sample: ImuSample {
                        timestamp_ns,
                        accel,
                        gyro,
                    },
                    raw: RawImuSample {
                        gyro_ticks,
                        accel_ticks,
                        video_ticks,
                        temperature,
                        gyro: raw_gyro,
                        accel: raw_accel,
                    },
                });
            }
            SensorEvent::Imu(ImuPacket {
                host_arrival_ns: host_ns,
                report,
                samples,
            })
        }
        kind::FRAMES => {
            let sequence = c.u64()?;
            let width = c.u32()? as usize;
            let height = c.u32()? as usize;
            let cameras = c.u8()? as usize;
            c.u8()?;
            let raw_rows = c.u16()? as usize;
            let crc = c.u32()?;
            let size = width
                .checked_mul(height)
                .filter(|&s| s <= MAX_PAYLOAD)
                .ok_or_else(|| bad("frame too large"))?;
            struct Entry {
                camera: usize,
                offset: usize,
                width: u32,
                height: u32,
                kind: CameraFrameKind,
                gain: u32,
                exposure_us: f32,
                sequence: u64,
                arrival: u64,
                midpoint: u64,
                sensor: u64,
            }
            let mut entries = Vec::with_capacity(cameras);
            for _ in 0..cameras {
                let camera = c.u32()? as usize;
                let offset = c.u32()? as usize;
                let w = c.u32()?;
                let h = c.u32()?;
                let kind = kind_from_code(c.u8()?).ok_or_else(|| bad("unknown frame kind"))?;
                c.u8()?;
                c.u16()?;
                entries.push(Entry {
                    camera,
                    offset,
                    width: w,
                    height: h,
                    kind,
                    gain: c.u32()?,
                    exposure_us: c.f32()?,
                    sequence: c.u64()?,
                    arrival: c.u64()?,
                    midpoint: c.u64()?,
                    sensor: c.u64()?,
                });
            }
            let encoding = ImageEncoding::from_code(c.u8()?)
                .ok_or_else(|| bad("unknown image encoding"))?;
            let length = c.u32()? as usize;
            let data = c.bytes(length)?;
            let mut pixels = vec![0u8; size];
            match encoding {
                ImageEncoding::Raw => {
                    if data.len() != size {
                        return Err(bad("raw image of the wrong size"));
                    }
                    pixels.copy_from_slice(data);
                }
                ImageEncoding::Rice1 => codec::decode(data, width, height, raw_rows, &mut pixels)
                    .map_err(|e| bad(&e.to_string()))?,
            }
            image_ok = crc32(&pixels) == crc;
            let buffer: Arc<[u8]> = pixels.into();
            let mut frames = Vec::with_capacity(cameras);
            for e in entries {
                let fits = e.width as usize <= width
                    && e.height > 0
                    && e.offset + width * (e.height as usize - 1) + e.width as usize <= size;
                if !fits {
                    return Err(bad("camera image outside its frame"));
                }
                let mut frame = CameraFrame::new(buffer.clone(), e.offset, width, e.width, e.height);
                frame.camera = e.camera;
                frame.kind = e.kind;
                frame.sequence = e.sequence;
                frame.host_arrival_ns = e.arrival;
                frame.host_exposure_midpoint_ns = e.midpoint;
                frame.sensor_exposure_midpoint_ns = (e.sensor != NO_TIME).then_some(e.sensor);
                frame.exposure_us = e.exposure_us;
                frame.gain = e.gain;
                frames.push(frame);
            }
            SensorEvent::Frames(FrameSet {
                sequence,
                host_delivered_ns: host_ns,
                frames,
            })
        }
        kind::EXPOSURE => {
            let exposure_us = c.u16()?;
            let gain = c.u8()?;
            let state = state_from_code(c.u8()?).ok_or_else(|| bad("unknown exposure state"))?;
            SensorEvent::Exposure(ExposureChange {
                host_ns,
                settings: ExposureSettings { exposure_us, gain },
                brightness: c.f64()?,
                state,
            })
        }
        kind::LOSS => {
            let kind = LossKind::from_code(c.u8()?).ok_or_else(|| bad("unknown loss kind"))?;
            SensorEvent::Loss(Loss {
                host_ns,
                kind,
                count: c.u64()?,
            })
        }
        kind::NOTE => {
            let text = String::from_utf8_lossy(c.bytes(payload.len())?).into_owned();
            SensorEvent::Note(Note { host_ns, text })
        }
        other => return Err(bad(&format!("unknown record kind {other}"))),
    };
    c.done()?;
    Ok((event, image_ok))
}

/// Appends a record (header and payload) to `out`.
pub fn encode_record(kind: u8, host_ns: u64, payload: &[u8], out: &mut Vec<u8>) {
    out.extend_from_slice(&RECORD_MAGIC);
    out.u8(kind);
    out.u8(0);
    out.u16(0);
    out.u32(payload.len() as u32);
    out.u64(host_ns);
    out.u32(crc32(payload));
    out.extend_from_slice(payload);
}

/// A decoded record header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordHeader {
    /// Record kind.
    pub kind: u8,
    /// Payload length.
    pub length: usize,
    /// Host time.
    pub host_ns: u64,
    /// CRC-32 of the payload.
    pub crc: u32,
}

/// Decodes a record header.
pub fn decode_record_header(bytes: &[u8; RECORD_HEADER_SIZE]) -> HmdResult<RecordHeader> {
    if bytes[..4] != RECORD_MAGIC {
        return Err(bad("record does not start with its magic number"));
    }
    let mut c = Cursor::new(&bytes[4..]);
    let kind = c.u8()?;
    c.u8()?;
    c.u16()?;
    let length = c.u32()? as usize;
    if length > MAX_PAYLOAD {
        return Err(bad("record too large"));
    }
    Ok(RecordHeader {
        kind,
        length,
        host_ns: c.u64()?,
        crc: c.u32()?,
    })
}

/// The file header.
pub fn file_header() -> [u8; FILE_HEADER_SIZE] {
    let mut h = [0u8; FILE_HEADER_SIZE];
    h[..8].copy_from_slice(&FILE_MAGIC);
    h[8..12].copy_from_slice(&FORMAT_VERSION.to_le_bytes());
    h
}

/// Payload of the end record: events written and their digest.
pub fn end_payload(events: u64, digest: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(16);
    out.u64(events);
    out.u64(digest);
    out
}

/// Decodes the end record's payload.
pub fn decode_end(payload: &[u8]) -> HmdResult<(u64, u64)> {
    let mut c = Cursor::new(payload);
    let out = (c.u64()?, c.u64()?);
    c.done()?;
    Ok(out)
}

/// A 64-bit FNV-1a digest over a stream of events: kind, host time and the
/// payload without stored pixels (frames contribute the CRC of their pixels
/// instead). Equal digests mean equal streams, field for field.
#[derive(Debug, Clone, Copy)]
pub struct Digest(u64);

impl Default for Digest {
    fn default() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl Digest {
    /// Adds raw bytes.
    pub fn update_bytes(&mut self, bytes: &[u8]) {
        let mut h = self.0;
        for &b in bytes {
            h ^= b as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        self.0 = h;
    }

    /// Adds an event whose record payload (as written) is `payload`, of
    /// which the first `prefix` bytes are covered (see
    /// [`encode_payload`]).
    pub fn update_encoded(&mut self, kind: u8, host_ns: u64, payload: &[u8], prefix: usize) {
        self.update_bytes(&[kind]);
        self.update_bytes(&host_ns.to_le_bytes());
        self.update_bytes(&payload[..prefix]);
    }

    /// Adds an event.
    pub fn update(&mut self, event: &SensorEvent) -> HmdResult<()> {
        let mut payload = Vec::new();
        let prefix = encode_payload(event, ImageMode::CrcOnly, &mut payload)?;
        self.update_encoded(event_kind(event), event.host_ns(), &payload, prefix);
        Ok(())
    }

    /// The digest value.
    pub fn value(&self) -> u64 {
        self.0
    }
}
