// The capability and buffer flag values below are taken from the
// linuxvideo crate, version 0.3.5 (https://github.com/SludgePhD/LinuxVideo),
// file src/shared.rs, licensed under the Zero-Clause BSD licence (0BSD). See
// THIRD-PARTY-NOTICES.txt in the workspace root.

//! Direct access to Linux V4L2 (Video4Linux2) capture devices.
//!
//! This talks to the kernel's video device nodes with plain system calls
//! (`ioctl`, `mmap`, `poll`), so no C library is involved. Devices are located
//! by scanning `/sys/class/video4linux`, which needs no special permission;
//! opening one needs read/write access to its `/dev/videoN` node (normally
//! granted through the `video` group).
//!
//! Only streaming capture of single-planar video into driver-allocated,
//! memory-mapped buffers is supported. A [`Stream`]
//! owns its buffers: [`Stream::dequeue`] lends one filled buffer to a closure
//! and gives it back to the driver as soon as the closure returns.
//!
//! `codebrix_hmd_wmr::camera` uses it to capture the Samsung HMD Odyssey's tracking
//! cameras, which reach the host through the USB Video Class (`uvcvideo`) driver;
//! the device-specific knowledge (frame layout, metadata, timing) is there. What a
//! buffer's timestamp marks depends on the driver (the flags say which clock and, where
//! the driver says, which moment); on the Odyssey's camera node it is the host
//! `CLOCK_MONOTONIC` time of the frame's first USB payload, from which `codebrix_hmd_wmr`
//! estimates the middle of the exposure.
//!
//! Two small system-level helpers used across the workspace live here as
//! well, because they need the same raw system calls: [`monotonic_ns`] (the
//! host clock of all sensor timestamps) and [`sched`] (thread priorities).

#![warn(missing_docs)]

mod raw;
pub mod sched;

use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Device capability: single-planar video capture.
pub const CAP_VIDEO_CAPTURE: u32 = 0x0000_0001;
/// Device capability: streaming I/O.
pub const CAP_STREAMING: u32 = 0x0400_0000;

/// Buffer flag: the driver reports the buffer's data as damaged.
pub const BUF_FLAG_ERROR: u32 = 0x0000_0040;
/// Mask of the buffer flags that say which clock the timestamp is from.
pub const BUF_FLAG_TIMESTAMP_MASK: u32 = 0x0000_e000;
/// Timestamp clock: `CLOCK_MONOTONIC`.
pub const BUF_FLAG_TIMESTAMP_MONOTONIC: u32 = 0x0000_2000;
/// Mask of the buffer flags that say which moment the timestamp marks.
pub const BUF_FLAG_TSTAMP_SRC_MASK: u32 = 0x0007_0000;
/// Timestamp moment: start of exposure (otherwise: end of frame).
pub const BUF_FLAG_TSTAMP_SRC_SOE: u32 = 0x0001_0000;

/// Builds a four-character code as V4L2 uses for pixel and metadata formats.
pub const fn fourcc(code: &[u8; 4]) -> u32 {
    u32::from_le_bytes(*code)
}

/// Pixel format `GREY`: 8-bit greyscale.
pub const PIX_FMT_GREY: u32 = fourcc(b"GREY");

/// Where a USB video device node sits on the bus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsbLocation {
    /// USB vendor identifier.
    pub vendor_id: u16,
    /// USB product identifier.
    pub product_id: u16,
    /// Number of the USB interface the node belongs to.
    pub interface_number: u8,
    /// Bus number.
    pub bus_number: u8,
    /// The kernel's name for the USB device (for example `2-4.1`).
    pub device_path: String,
}

/// A video device node found on the system (not yet opened).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoNodeInfo {
    /// Device node, for example `/dev/video2`.
    pub node: PathBuf,
    /// Name reported by the driver.
    pub name: String,
    /// USB location, if the node belongs to a USB device.
    pub usb: Option<UsbLocation>,
}

/// Lists every video device node on the system, sorted by node name.
pub fn enumerate() -> io::Result<Vec<VideoNodeInfo>> {
    let mut found = Vec::new();
    for entry in fs::read_dir("/sys/class/video4linux")? {
        let entry = entry?;
        let name = fs::read_to_string(entry.path().join("name"))
            .map(|n| n.trim().to_string())
            .unwrap_or_default();
        // `device` points at the USB interface directory for USB devices.
        let usb = fs::canonicalize(entry.path().join("device"))
            .ok()
            .and_then(|interface| usb_location(&interface));
        found.push(VideoNodeInfo {
            node: PathBuf::from("/dev").join(entry.file_name()),
            name,
            usb,
        });
    }
    found.sort_by_key(|info| node_number(&info.node));
    Ok(found)
}

/// Sort key that orders `/dev/video10` after `/dev/video9`.
fn node_number(node: &Path) -> (usize, String) {
    let name = node
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let digits = name.trim_start_matches(|c: char| !c.is_ascii_digit());
    (digits.parse().unwrap_or(usize::MAX), name)
}

/// Reads the USB location of an interface directory in sysfs.
fn usb_location(interface: &Path) -> Option<UsbLocation> {
    let read = |path: PathBuf| fs::read_to_string(path).ok().map(|s| s.trim().to_string());
    let device = interface.parent()?;
    let hex16 = |name: &str| u16::from_str_radix(&read(device.join(name))?, 16).ok();
    Some(UsbLocation {
        vendor_id: hex16("idVendor")?,
        product_id: hex16("idProduct")?,
        interface_number: u8::from_str_radix(&read(interface.join("bInterfaceNumber"))?, 16)
            .ok()?,
        bus_number: read(device.join("busnum"))?.parse().ok()?,
        device_path: device.file_name()?.to_string_lossy().into_owned(),
    })
}

/// Reads `CLOCK_MONOTONIC` in nanoseconds: the clock V4L2 buffer timestamps
/// use (see [`BUF_FLAG_TIMESTAMP_MONOTONIC`]).
pub fn monotonic_ns() -> u64 {
    let mut now = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `now` is a valid, writable timespec for the duration of the call.
    let result = unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut now) };
    // CLOCK_MONOTONIC is always available on Linux; a failure would leave 0.
    debug_assert_eq!(result, 0);
    now.tv_sec as u64 * 1_000_000_000 + now.tv_nsec as u64
}

/// What a device node can do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capabilities {
    /// Driver name (for example `uvcvideo`).
    pub driver: String,
    /// Device name.
    pub card: String,
    /// Bus location as the driver describes it.
    pub bus_info: String,
    /// Capabilities of this node (`CAP_*` flags).
    pub device_caps: u32,
}

impl Capabilities {
    /// Whether the node delivers video frames.
    pub fn video_capture(&self) -> bool {
        self.device_caps & CAP_VIDEO_CAPTURE != 0
    }

    /// Whether the node supports streaming I/O.
    pub fn streaming(&self) -> bool {
        self.device_caps & CAP_STREAMING != 0
    }
}

/// A video capture format as the driver accepted it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelFormat {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Four-character code of the pixel format.
    pub fourcc: u32,
    /// Bytes from the start of one row to the start of the next.
    pub bytes_per_line: u32,
    /// Size of one image in bytes.
    pub size_image: u32,
}

/// Converts a NUL-padded byte field into a string.
fn c_string(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

/// Issues an ioctl whose argument is a pointer to `T`.
///
/// # Safety
///
/// `request` must be a request whose argument is a `T` (as the request
/// number's size field and the kernel interface define it).
unsafe fn ioctl<T>(file: &File, request: libc::c_ulong, argument: &mut T) -> io::Result<()> {
    loop {
        // SAFETY: the caller guarantees that the request takes a `T`;
        // `argument` is valid for reads and writes of a `T` for the call.
        let result = unsafe { libc::ioctl(file.as_raw_fd(), request, argument as *mut T) };
        if result >= 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

/// An open video device node.
#[derive(Debug)]
pub struct VideoDevice {
    file: File,
    info: VideoNodeInfo,
}

impl VideoDevice {
    /// Opens the node for reading and writing, in non-blocking mode (waits
    /// are done with `poll`).
    pub fn open(info: &VideoNodeInfo) -> io::Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
            .open(&info.node)
            .map_err(|e| {
                io::Error::new(
                    e.kind(),
                    format!("cannot open {} ({}): {e}", info.node.display(), info.name),
                )
            })?;
        Ok(Self {
            file,
            info: info.clone(),
        })
    }

    /// Description of the node this handle was opened from.
    pub fn info(&self) -> &VideoNodeInfo {
        &self.info
    }

    /// Asks the driver what the node can do.
    pub fn capabilities(&self) -> io::Result<Capabilities> {
        // SAFETY: all-zero bytes are a valid `Capability` (integers and arrays).
        let mut caps: raw::Capability = unsafe { std::mem::zeroed() };
        // SAFETY: VIDIOC_QUERYCAP takes a `struct v4l2_capability`.
        unsafe { ioctl(&self.file, raw::VIDIOC_QUERYCAP, &mut caps)? };
        Ok(Capabilities {
            driver: c_string(&caps.driver),
            card: c_string(&caps.card),
            bus_info: c_string(&caps.bus_info),
            device_caps: caps.device_caps,
        })
    }

    /// Selects the video capture format. The driver may adjust the request;
    /// the format it chose is returned.
    pub fn set_video_format(&self, width: u32, height: u32, fourcc: u32) -> io::Result<PixelFormat> {
        // SAFETY: all-zero bytes are a valid `Format` (plain integers).
        let mut format: raw::Format = unsafe { std::mem::zeroed() };
        format.type_ = raw::BUF_TYPE_VIDEO_CAPTURE;
        format.fmt.pix = raw::PixFormat {
            width,
            height,
            pixelformat: fourcc,
            field: raw::FIELD_ANY,
            bytesperline: 0,
            sizeimage: 0,
            colorspace: 0,
            priv_: 0,
            flags: 0,
            enc: 0,
            quantization: 0,
            xfer_func: 0,
        };
        // SAFETY: VIDIOC_S_FMT takes a `struct v4l2_format`.
        unsafe { ioctl(&self.file, raw::VIDIOC_S_FMT, &mut format)? };
        // SAFETY: for a video capture buffer type the driver fills `pix`.
        let pix = unsafe { format.fmt.pix };
        Ok(PixelFormat {
            width: pix.width,
            height: pix.height,
            fourcc: pix.pixelformat,
            bytes_per_line: pix.bytesperline,
            size_image: pix.sizeimage,
        })
    }

    /// Selects the time between frames, as a fraction of a second. Returns
    /// the interval the driver chose.
    pub fn set_frame_interval(&self, numerator: u32, denominator: u32) -> io::Result<(u32, u32)> {
        // SAFETY: all-zero bytes are a valid `StreamParm` (plain integers).
        let mut parm: raw::StreamParm = unsafe { std::mem::zeroed() };
        parm.type_ = raw::BUF_TYPE_VIDEO_CAPTURE;
        // SAFETY: VIDIOC_G_PARM takes a `struct v4l2_streamparm`.
        unsafe { ioctl(&self.file, raw::VIDIOC_G_PARM, &mut parm)? };
        // SAFETY: for a video capture buffer type the driver fills `capture`.
        if unsafe { parm.parm.capture }.capability & raw::CAP_TIMEPERFRAME == 0 {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "the device does not support setting the frame interval",
            ));
        }
        parm.parm.capture = raw::CaptureParm {
            capability: 0,
            capturemode: 0,
            timeperframe: raw::Fract {
                numerator,
                denominator,
            },
            extendedmode: 0,
            readbuffers: 0,
            reserved: [0; 4],
        };
        // SAFETY: VIDIOC_S_PARM takes a `struct v4l2_streamparm`.
        unsafe { ioctl(&self.file, raw::VIDIOC_S_PARM, &mut parm)? };
        // SAFETY: as above.
        let chosen = unsafe { parm.parm.capture }.timeperframe;
        Ok((chosen.numerator, chosen.denominator))
    }

    /// Allocates `count` video capture buffers, maps them, queues them all
    /// and starts streaming. The driver may allocate a different number of
    /// buffers (see [`Stream::buffer_count`]).
    pub fn start(self, count: u32) -> io::Result<Stream> {
        let mut request = raw::RequestBuffers {
            count,
            type_: raw::BUF_TYPE_VIDEO_CAPTURE,
            memory: raw::MEMORY_MMAP,
            capabilities: 0,
            reserved: [0],
        };
        // SAFETY: VIDIOC_REQBUFS takes a `struct v4l2_requestbuffers`.
        unsafe { ioctl(&self.file, raw::VIDIOC_REQBUFS, &mut request)? };
        if request.count == 0 {
            return Err(io::Error::new(
                io::ErrorKind::OutOfMemory,
                "the driver allocated no buffers",
            ));
        }
        // From here on the stream's Drop releases whatever was set up.
        let mut stream = Stream {
            device: self,
            mappings: Vec::new(),
            streaming: false,
            allocated: true,
        };
        for index in 0..request.count {
            let mut buffer = stream.empty_buffer();
            buffer.index = index;
            // SAFETY: VIDIOC_QUERYBUF takes a `struct v4l2_buffer`.
            unsafe { ioctl(&stream.device.file, raw::VIDIOC_QUERYBUF, &mut buffer)? };
            let length = buffer.length as usize;
            // SAFETY: for MMAP buffers the driver sets `m.offset`.
            let offset = unsafe { buffer.m.offset };
            // SAFETY: maps `length` bytes of the device at the offset the
            // driver gave for this buffer; the result is checked below.
            let pointer = unsafe {
                libc::mmap(
                    std::ptr::null_mut(),
                    length,
                    libc::PROT_READ | libc::PROT_WRITE,
                    libc::MAP_SHARED,
                    stream.device.file.as_raw_fd(),
                    offset as libc::off_t,
                )
            };
            if pointer == libc::MAP_FAILED {
                return Err(io::Error::last_os_error());
            }
            stream.mappings.push(Mapping {
                pointer: pointer.cast(),
                length,
            });
        }
        for index in 0..request.count {
            stream.queue(index)?;
        }
        let mut argument = raw::BUF_TYPE_VIDEO_CAPTURE as libc::c_int;
        // SAFETY: VIDIOC_STREAMON takes an `int` (the buffer type).
        unsafe { ioctl(&stream.device.file, raw::VIDIOC_STREAMON, &mut argument)? };
        stream.streaming = true;
        Ok(stream)
    }
}

/// One driver buffer mapped into this process.
#[derive(Debug)]
struct Mapping {
    pointer: *mut u8,
    length: usize,
}

// SAFETY: the mapping is plain shared memory owned by the stream; it is only
// read through `&Stream` / `&mut Stream`, so moving the stream to another
// thread is sound.
unsafe impl Send for Mapping {}

/// A filled buffer lent out by [`Stream::dequeue`].
#[derive(Debug)]
pub struct DequeuedBuffer<'a> {
    /// The bytes the driver filled.
    pub data: &'a [u8],
    /// Index of the driver buffer.
    pub index: u32,
    /// The driver's frame counter.
    pub sequence: u32,
    /// Buffer flags (`BUF_FLAG_*`).
    pub flags: u32,
    /// Timestamp in nanoseconds, on the clock the flags name (normally
    /// `CLOCK_MONOTONIC`, see [`monotonic_ns`]).
    pub timestamp_ns: u64,
}

impl DequeuedBuffer<'_> {
    /// Whether the driver marked the data as damaged.
    pub fn is_error(&self) -> bool {
        self.flags & BUF_FLAG_ERROR != 0
    }

    /// Whether the timestamp is on `CLOCK_MONOTONIC`.
    pub fn timestamp_is_monotonic(&self) -> bool {
        self.flags & BUF_FLAG_TIMESTAMP_MASK == BUF_FLAG_TIMESTAMP_MONOTONIC
    }

    /// Whether the timestamp marks the start of exposure (otherwise it marks
    /// the end of the frame).
    pub fn timestamp_is_start_of_exposure(&self) -> bool {
        self.flags & BUF_FLAG_TSTAMP_SRC_MASK == BUF_FLAG_TSTAMP_SRC_SOE
    }
}

/// A streaming device node with its mapped buffers.
///
/// Dropping the stream stops streaming, unmaps the buffers and frees them.
#[derive(Debug)]
pub struct Stream {
    device: VideoDevice,
    mappings: Vec<Mapping>,
    streaming: bool,
    allocated: bool,
}

impl Stream {
    /// The device node.
    pub fn device(&self) -> &VideoDevice {
        &self.device
    }

    /// How many buffers the driver allocated.
    pub fn buffer_count(&self) -> usize {
        self.mappings.len()
    }

    fn empty_buffer(&self) -> raw::Buffer {
        // SAFETY: all-zero bytes are a valid `Buffer` (integers, a timeval
        // and unions of integers).
        let mut buffer: raw::Buffer = unsafe { std::mem::zeroed() };
        buffer.type_ = raw::BUF_TYPE_VIDEO_CAPTURE;
        buffer.memory = raw::MEMORY_MMAP;
        buffer
    }

    fn queue(&mut self, index: u32) -> io::Result<()> {
        let mut buffer = self.empty_buffer();
        buffer.index = index;
        // SAFETY: VIDIOC_QBUF takes a `struct v4l2_buffer`.
        unsafe { ioctl(&self.device.file, raw::VIDIOC_QBUF, &mut buffer) }
    }

    /// Waits up to `timeout` for a filled buffer. If one arrives, lends it
    /// to `consume`, queues it again and returns what `consume` returned;
    /// returns `Ok(None)` on timeout.
    pub fn dequeue<T>(
        &mut self,
        timeout: Duration,
        consume: impl FnOnce(&DequeuedBuffer<'_>) -> T,
    ) -> io::Result<Option<T>> {
        if !self.streaming {
            return Err(io::Error::new(
                io::ErrorKind::NotConnected,
                "the stream has been stopped",
            ));
        }
        if !wait_readable(&self.device.file, timeout)? {
            return Ok(None);
        }
        let mut buffer = self.empty_buffer();
        // SAFETY: VIDIOC_DQBUF takes a `struct v4l2_buffer`.
        match unsafe { ioctl(&self.device.file, raw::VIDIOC_DQBUF, &mut buffer) } {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(None),
            Err(e) => return Err(e),
        }
        let mapping = self.mappings.get(buffer.index as usize).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("the driver returned unknown buffer {}", buffer.index),
            )
        })?;
        let used = (buffer.bytesused as usize).min(mapping.length);
        // SAFETY: the mapping is `length` bytes long and stays mapped while
        // `self` is borrowed; the driver does not write to a dequeued buffer
        // until it is queued again below.
        let data = unsafe { std::slice::from_raw_parts(mapping.pointer, used) };
        let lent = DequeuedBuffer {
            data,
            index: buffer.index,
            sequence: buffer.sequence,
            flags: buffer.flags,
            timestamp_ns: buffer.timestamp.tv_sec as u64 * 1_000_000_000
                + buffer.timestamp.tv_usec as u64 * 1_000,
        };
        let result = consume(&lent);
        self.queue(buffer.index)?;
        Ok(Some(result))
    }

    /// Stops streaming. Buffers stay mapped until the stream is dropped.
    pub fn stop(&mut self) -> io::Result<()> {
        if !self.streaming {
            return Ok(());
        }
        self.streaming = false;
        let mut argument = raw::BUF_TYPE_VIDEO_CAPTURE as libc::c_int;
        // SAFETY: VIDIOC_STREAMOFF takes an `int` (the buffer type).
        unsafe { ioctl(&self.device.file, raw::VIDIOC_STREAMOFF, &mut argument) }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        let _ = self.stop();
        for mapping in self.mappings.drain(..) {
            // SAFETY: the pointer and length are exactly what mmap returned
            // and was given; nothing borrows the mapping any more.
            unsafe { libc::munmap(mapping.pointer.cast(), mapping.length) };
        }
        if self.allocated {
            self.allocated = false;
            let mut request = raw::RequestBuffers {
                count: 0,
                type_: raw::BUF_TYPE_VIDEO_CAPTURE,
                memory: raw::MEMORY_MMAP,
                capabilities: 0,
                reserved: [0],
            };
            // SAFETY: VIDIOC_REQBUFS takes a `struct v4l2_requestbuffers`.
            let _ = unsafe { ioctl(&self.device.file, raw::VIDIOC_REQBUFS, &mut request) };
        }
    }
}

/// Waits up to `timeout` until `file` is readable. Returns `Ok(false)` on
/// timeout.
fn wait_readable(file: &File, timeout: Duration) -> io::Result<bool> {
    let mut poll_fd = libc::pollfd {
        fd: file.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // Round up, so a sub-millisecond timeout still waits instead of polling.
    let millis = timeout.as_micros().div_ceil(1000).min(i32::MAX as u128) as i32;
    loop {
        // SAFETY: `poll_fd` is a valid pollfd for the duration of the call.
        let ready = unsafe { libc::poll(&mut poll_fd, 1, millis) };
        if ready < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(error);
        }
        if ready == 0 {
            return Ok(false);
        }
        if poll_fd.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0
            && poll_fd.revents & libc::POLLIN == 0
        {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "the video device reported an error or was disconnected",
            ));
        }
        return Ok(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fourcc_codes_are_little_endian() {
        assert_eq!(PIX_FMT_GREY, 0x5945_5247);
    }

    #[test]
    fn nodes_sort_numerically() {
        let mut nodes = [
            PathBuf::from("/dev/video10"),
            PathBuf::from("/dev/video9"),
            PathBuf::from("/dev/video0"),
        ];
        nodes.sort_by_key(|n| node_number(n));
        assert_eq!(nodes[0], PathBuf::from("/dev/video0"));
        assert_eq!(nodes[2], PathBuf::from("/dev/video10"));
    }

    #[test]
    fn monotonic_clock_advances() {
        let a = monotonic_ns();
        let b = monotonic_ns();
        assert!(b >= a && a > 0);
    }
}
