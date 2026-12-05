//! A small synchronous client of the PulseAudio native protocol (spoken by
//! PipeWire's pulse server), built on the message types of the `pulseaudio`
//! crate. One connection, blocking reads with a short timeout, no async
//! runtime: the audio thread owns the socket.

use std::ffi::CString;
use std::io::{Cursor, ErrorKind, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use pulseaudio::protocol::stream::{BufferAttr, StreamFlags};
use pulseaudio::protocol::{
    self, ChannelMap, ChannelVolume, Command, CommandReply, DESCRIPTOR_SIZE, Descriptor, Prop,
    Props, SampleFormat, SampleSpec, TagStructReader, Volume,
};

use crate::api::{AudioError, OutputTarget, SAMPLE_RATE, SinkDescription};

/// USB vendor and product id of the headset's audio device (Samsung
/// 04e8:7083, as the Samsung HMD Odyssey (2017) enumerates; a separate USB
/// device from the headset's control device 04e8:7310, and it also presents
/// the "Consumer Control" input of the headset's volume buttons, see
/// setup/70-odyssey-hmd.rules).
pub(crate) const HEADSET_USB_ID: (&str, &str) = ("04e8", "7083");

/// Bytes per frame of the stream format (two 32-bit floats).
pub(crate) const FRAME_BYTES: usize = 8;

/// A message from the server. (Not boxed: boxing the large variant would
/// allocate for every message on the audio thread.)
#[derive(Debug)]
#[allow(clippy::large_enum_variant)]
pub(crate) enum Incoming {
    /// A command or reply; for [`Command::Reply`] the payload starts at
    /// byte `offset` of [`Conn::payload`].
    Command {
        seq: u32,
        cmd: Command,
        offset: usize,
    },
    /// A command the protocol crate could not parse (ignored).
    Unknown,
    /// Stream data for a record stream, in [`Conn::payload`].
    Memblock { channel: u32 },
}

/// A connection to the sound server.
#[derive(Debug)]
pub(crate) struct Conn {
    sock: UnixStream,
    /// The protocol version agreed with the server (the lower of the two).
    pub version: u16,
    seq: u32,
    /// The payload of the last message read.
    pub payload: Vec<u8>,
    encode: Vec<u8>,
}

fn socket_path(explicit: Option<&Path>) -> Option<PathBuf> {
    explicit
        .map(Path::to_path_buf)
        .or_else(pulseaudio::socket_path_from_env)
}

fn prop_str(props: &Props, key: &[u8]) -> String {
    props
        .get_bytes(std::ffi::CStr::from_bytes_with_nul(key).unwrap_or(c""))
        .map(|b| {
            String::from_utf8_lossy(b)
                .trim_end_matches('\0')
                .to_string()
        })
        .unwrap_or_default()
}

fn prop(props: &Props, p: Prop) -> String {
    props
        .get(p)
        .map(|b| {
            String::from_utf8_lossy(b)
                .trim_end_matches('\0')
                .to_string()
        })
        .unwrap_or_default()
}

/// Whether a sink's properties identify the headset's headphones: USB
/// vendor and product id 04e8:7083 (from the device properties or ALSA's
/// component string "USB04e8:7083").
pub(crate) fn is_headset(props: &Props) -> bool {
    let vid = prop(props, Prop::DeviceVendorId).to_ascii_lowercase();
    let pid = prop(props, Prop::DeviceProductId).to_ascii_lowercase();
    let ids = vid.trim_start_matches("0x") == HEADSET_USB_ID.0
        && pid.trim_start_matches("0x") == HEADSET_USB_ID.1;
    let components = prop_str(props, b"alsa.components\0").to_ascii_lowercase();
    ids || components.contains(&format!("usb{}:{}", HEADSET_USB_ID.0, HEADSET_USB_ID.1))
}

fn format_name(f: SampleFormat) -> String {
    match f {
        SampleFormat::S16Le => "s16le".into(),
        SampleFormat::Float32Le => "float32le".into(),
        SampleFormat::S32Le => "s32le".into(),
        SampleFormat::S24Le => "s24le".into(),
        other => format!("{other:?}").to_lowercase(),
    }
}

impl Conn {
    /// Connects, authenticates and names the client.
    pub fn connect(server: Option<&Path>, app_name: &str) -> Result<Conn, AudioError> {
        let path = socket_path(server)
            .ok_or_else(|| AudioError::NoServer("no PulseAudio socket found".into()))?;
        let sock = UnixStream::connect(&path)
            .map_err(|e| AudioError::NoServer(format!("{}: {e}", path.display())))?;
        sock.set_read_timeout(Some(Duration::from_millis(100)))?;
        sock.set_write_timeout(Some(Duration::from_millis(500)))?;
        let mut c = Conn {
            sock,
            version: protocol::MAX_VERSION,
            seq: 0,
            payload: Vec::with_capacity(64 * 1024),
            encode: vec![0; 512],
        };
        let cookie = pulseaudio::cookie_path_from_env()
            .and_then(|p| std::fs::read(p).ok())
            .unwrap_or_default();
        let auth: protocol::AuthReply = c.roundtrip(Command::Auth(protocol::AuthParams {
            version: protocol::MAX_VERSION,
            supports_shm: false,
            supports_memfd: false,
            cookie,
        }))?;
        c.version = protocol::MAX_VERSION.min(auth.version);
        let mut props = Props::new();
        props.set(
            Prop::ApplicationName,
            CString::new(app_name.replace('\0', " ")).unwrap_or_default(),
        );
        let _: protocol::SetClientNameReply = c.roundtrip(Command::SetClientName(props))?;
        Ok(c)
    }

    /// Sends a command (allocates; for setup, not for the render path).
    pub fn send(&mut self, cmd: &Command) -> Result<u32, AudioError> {
        self.seq = self.seq.wrapping_add(1) & 0x7fff_ffff;
        let seq = self.seq;
        protocol::write_command_message(&mut self.sock, seq, cmd, self.version)?;
        Ok(seq)
    }

    /// Sends a command encoded into a preallocated buffer (no allocation).
    pub fn send_quick(&mut self, seq: u32, cmd: &Command) -> Result<(), AudioError> {
        let len = protocol::encode_command_message(&mut self.encode[..], seq, cmd, self.version)?;
        self.sock.write_all(&self.encode[..len])?;
        Ok(())
    }

    /// Sends stream data: one descriptor and the bytes, in one write.
    /// `buf` must hold [`DESCRIPTOR_SIZE`] free bytes before the data.
    pub fn send_memblock(&mut self, channel: u32, buf: &mut [u8]) -> Result<(), AudioError> {
        let desc = Descriptor {
            length: (buf.len() - DESCRIPTOR_SIZE) as u32,
            channel,
            offset: 0,
            flags: protocol::DescriptorFlags::empty(),
        };
        let head: &mut [u8; DESCRIPTOR_SIZE] = (&mut buf[..DESCRIPTOR_SIZE])
            .try_into()
            .map_err(|_| AudioError::Protocol("short buffer".into()))?;
        protocol::encode_descriptor(head, &desc);
        self.sock.write_all(buf)?;
        Ok(())
    }

    /// Fills `buf` completely. Returns `Ok(false)` if the read timed out
    /// before the first byte and `may_time_out` is set.
    fn read_full(&mut self, buf: &mut [u8], may_time_out: bool) -> Result<bool, AudioError> {
        let mut got = 0;
        let mut waits = 0;
        while got < buf.len() {
            match self.sock.read(&mut buf[got..]) {
                Ok(0) => {
                    return Err(AudioError::NoServer(
                        "the server closed the connection".into(),
                    ));
                }
                Ok(n) => got += n,
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    if got == 0 && may_time_out {
                        return Ok(false);
                    }
                    waits += 1;
                    if waits > 50 {
                        return Err(AudioError::NoServer("the server stopped responding".into()));
                    }
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(AudioError::Io(e)),
            }
        }
        Ok(true)
    }

    /// Reads the next message; `Ok(None)` if nothing arrived within the
    /// socket timeout (100 ms) and `may_time_out` is set.
    pub fn read(&mut self, may_time_out: bool) -> Result<Option<Incoming>, AudioError> {
        let mut head = [0u8; DESCRIPTOR_SIZE];
        if !self.read_full(&mut head, may_time_out)? {
            return Ok(None);
        }
        let desc = protocol::read_descriptor(&mut &head[..])?;
        let len = desc.length as usize;
        if len > protocol::MAX_MEMBLOCKQ_LENGTH {
            return Err(AudioError::Protocol(format!("message of {len} bytes")));
        }
        self.payload.resize(len, 0);
        let mut payload = std::mem::take(&mut self.payload);
        let r = self.read_full(&mut payload, false);
        self.payload = payload;
        r?;
        if desc.channel != u32::MAX {
            return Ok(Some(Incoming::Memblock {
                channel: desc.channel,
            }));
        }
        let mut cur = Cursor::new(&self.payload[..]);
        match Command::read_tag_prefixed(&mut cur, self.version) {
            Ok((seq, cmd)) => Ok(Some(Incoming::Command {
                seq,
                cmd,
                offset: cur.position() as usize,
            })),
            Err(_) => Ok(Some(Incoming::Unknown)),
        }
    }

    /// Parses the reply payload of the last message.
    pub fn parse_reply<T: CommandReply>(&self, offset: usize) -> Result<T, AudioError> {
        let mut cur = Cursor::new(&self.payload[offset..]);
        let mut ts = TagStructReader::new(&mut cur, self.version);
        Ok(ts.read::<T>()?)
    }

    /// Sends a command and waits for its reply, skipping unrelated messages.
    pub fn roundtrip<T: CommandReply>(&mut self, cmd: Command) -> Result<T, AudioError> {
        let seq = self.send(&cmd)?;
        let mut waited = 0;
        loop {
            match self.read(true)? {
                None => {
                    waited += 1;
                    if waited > 30 {
                        return Err(AudioError::Protocol(format!(
                            "no reply to {:?}",
                            std::mem::discriminant(&cmd)
                        )));
                    }
                }
                Some(Incoming::Command {
                    seq: s,
                    cmd: Command::Reply,
                    offset,
                }) if s == seq => return self.parse_reply(offset),
                Some(Incoming::Command {
                    seq: s,
                    cmd: Command::Error(e),
                    ..
                }) if s == seq => {
                    return Err(AudioError::Protocol(format!("server error {e:?}")));
                }
                Some(_) => {}
            }
        }
    }

    /// The server's default sink name.
    pub fn default_sink(&mut self) -> Result<String, AudioError> {
        let info: protocol::ServerInfo = self.roundtrip(Command::GetServerInfo)?;
        Ok(info
            .default_sink_name
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default())
    }

    /// All sinks.
    pub fn sinks(&mut self) -> Result<Vec<SinkDescription>, AudioError> {
        let default = self.default_sink()?;
        let list: protocol::SinkInfoList = self.roundtrip(Command::GetSinkInfoList)?;
        Ok(list.iter().map(|s| describe(s, &default)).collect())
    }

    /// Creates the playback stream (32-bit float stereo at 48 kHz).
    pub fn create_playback(
        &mut self,
        sink: &str,
        latency_ms: f32,
        stream_volume: f32,
        app_name: &str,
    ) -> Result<protocol::CreatePlaybackStreamReply, AudioError> {
        let frames = |ms: f32| ((ms / 1000.0) * SAMPLE_RATE as f32) as u32;
        let tlength = frames(latency_ms.max(10.0)) * FRAME_BYTES as u32;
        // Ask for data in quarter-latency steps (at least 64 frames). The
        // u32::MAX fields below mean "the server's default" in this protocol.
        let minreq = (tlength / 4).max(64 * FRAME_BYTES as u32);
        let mut props = Props::new();
        props.set(
            Prop::MediaName,
            CString::new(format!("{} audio", app_name.replace('\0', " "))).unwrap_or_default(),
        );
        props.set(Prop::MediaRole, c"game");
        let mut volume = ChannelVolume::empty();
        let v = Volume::from_linear(stream_volume.clamp(0.0, 1.0));
        volume.push(v);
        volume.push(v);
        let params = protocol::PlaybackStreamParams {
            sample_spec: SampleSpec {
                format: SampleFormat::Float32Le,
                channels: 2,
                sample_rate: SAMPLE_RATE,
            },
            channel_map: ChannelMap::stereo(),
            sink_name: Some(
                CString::new(sink).map_err(|_| AudioError::SinkNotFound(sink.to_string()))?,
            ),
            buffer_attr: BufferAttr {
                max_length: u32::MAX,
                target_length: tlength,
                pre_buffering: u32::MAX,
                minimum_request_length: minreq,
                fragment_size: u32::MAX,
            },
            cvolume: Some(volume),
            props,
            flags: StreamFlags {
                adjust_latency: true,
                // Never moved to another sink by the server: if the headset
                // goes, the stream is killed and the engine notices.
                no_move: true,
                start_muted: Some(false),
                ..Default::default()
            },
            ..Default::default()
        };
        self.roundtrip(Command::CreatePlaybackStream(params))
    }

    /// Creates a record stream from a source (32-bit float stereo at 48 kHz).
    pub fn create_record(
        &mut self,
        source: &str,
    ) -> Result<protocol::CreateRecordStreamReply, AudioError> {
        let mut props = Props::new();
        props.set(Prop::MediaName, c"codebrix-hmd-audio verification capture");
        let params = protocol::RecordStreamParams {
            sample_spec: SampleSpec {
                format: SampleFormat::Float32Le,
                channels: 2,
                sample_rate: SAMPLE_RATE,
            },
            channel_map: ChannelMap::stereo(),
            source_name: Some(
                CString::new(source).map_err(|_| AudioError::SinkNotFound(source.to_string()))?,
            ),
            buffer_attr: BufferAttr {
                max_length: u32::MAX,
                target_length: u32::MAX,
                pre_buffering: u32::MAX,
                minimum_request_length: u32::MAX,
                fragment_size: (SAMPLE_RATE / 50) * FRAME_BYTES as u32,
            },
            props,
            flags: StreamFlags {
                adjust_latency: true,
                no_move: true,
                start_muted: Some(false),
                ..Default::default()
            },
            ..Default::default()
        };
        self.roundtrip(Command::CreateRecordStream(params))
    }

    /// Removes a playback stream (best effort, no waiting for the reply).
    pub fn delete_playback(&mut self, channel: u32) {
        let _ = self.send(&Command::DeletePlaybackStream(channel));
        let _ = self.sock.flush();
    }

    /// Removes a record stream (best effort).
    pub fn delete_record(&mut self, channel: u32) {
        let _ = self.send(&Command::DeleteRecordStream(channel));
        let _ = self.sock.flush();
    }
}

fn describe(s: &protocol::SinkInfo, default: &str) -> SinkDescription {
    let name = s.name.to_string_lossy().into_owned();
    let vols = s.cvolume.channels();
    let volume_percent = if vols.is_empty() {
        0.0
    } else {
        vols.iter()
            .map(|v| v.as_u32() as f32 / 65536.0 * 100.0)
            .sum::<f32>()
            / vols.len() as f32
    };
    SinkDescription {
        index: s.index,
        is_headset: is_headset(&s.props),
        is_default: name == default,
        description: s
            .description
            .as_ref()
            .map(|d| d.to_string_lossy().into_owned())
            .unwrap_or_default(),
        name,
        format: format_name(s.sample_spec.format),
        channels: s.sample_spec.channels,
        sample_rate: s.sample_spec.sample_rate,
        volume_percent,
        monitor_source: s
            .monitor_source_name
            .as_ref()
            .map(|m| m.to_string_lossy().into_owned()),
    }
}

/// Picks the sink for `target`: (sink name, is the headset).
pub(crate) fn choose_sink(
    conn: &mut Conn,
    target: &OutputTarget,
) -> Result<(String, bool), AudioError> {
    let sinks = conn.sinks()?;
    let headset = sinks.iter().find(|s| s.is_headset);
    let default = sinks.iter().find(|s| s.is_default);
    match target {
        OutputTarget::Headset => {
            headset
                .map(|s| (s.name.clone(), true))
                .ok_or_else(|| AudioError::HeadsetNotFound {
                    available: sinks.iter().map(|s| s.name.clone()).collect(),
                })
        }
        OutputTarget::HeadsetOrDefault => headset
            .or(default)
            .map(|s| (s.name.clone(), s.is_headset))
            .ok_or_else(|| AudioError::SinkNotFound("default sink".into())),
        OutputTarget::DefaultSink => default
            .map(|s| (s.name.clone(), s.is_headset))
            .ok_or_else(|| AudioError::SinkNotFound("default sink".into())),
        OutputTarget::Sink(name) => sinks
            .iter()
            .find(|s| &s.name == name)
            .map(|s| (s.name.clone(), s.is_headset))
            .ok_or_else(|| AudioError::SinkNotFound(name.clone())),
    }
}
