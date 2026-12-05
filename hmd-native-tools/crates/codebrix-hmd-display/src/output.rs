//! Finding the headset's output through RandR, and describing its modes.
//!
//! Everything here only reads state: listing outputs never leases anything and
//! never changes the desktop's configuration.

use std::fmt;
use std::path::Path;
use std::str::FromStr;

use x11rb::connection::{Connection, RequestConnection as _};
use x11rb::protocol::randr::{self, ConnectionExt as _};
use x11rb::protocol::xproto::{self, ConnectionExt as _};
use x11rb::rust_connection::RustConnection;

use crate::DisplayError;

/// The full timings of one display mode, as RandR reports them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModeTimings {
    /// The RandR mode id.
    pub id: u32,
    /// The mode's name as the X server reports it (for example `2880x1600`).
    pub name: String,
    /// Visible width in pixels.
    pub width: u32,
    /// Visible height in pixels.
    pub height: u32,
    /// Pixel clock in hertz.
    pub dot_clock_hz: u64,
    /// Horizontal sync start, in pixels.
    pub hsync_start: u32,
    /// Horizontal sync end, in pixels.
    pub hsync_end: u32,
    /// Total line length including blanking, in pixels.
    pub htotal: u32,
    /// Horizontal skew.
    pub hskew: u32,
    /// Vertical sync start, in lines.
    pub vsync_start: u32,
    /// Vertical sync end, in lines.
    pub vsync_end: u32,
    /// Total frame height including blanking, in lines.
    pub vtotal: u32,
    /// The RandR mode flags (sync polarities, interlace, double scan...).
    pub flags: u32,
}

impl ModeTimings {
    /// RandR mode flag: interlaced mode.
    pub const FLAG_INTERLACE: u32 = 1 << 4;
    /// RandR mode flag: double-scanned mode.
    pub const FLAG_DOUBLE_SCAN: u32 = 1 << 5;

    pub(crate) fn from_randr(info: &randr::ModeInfo, name: String) -> Self {
        Self {
            id: info.id,
            name,
            width: u32::from(info.width),
            height: u32::from(info.height),
            dot_clock_hz: u64::from(info.dot_clock),
            hsync_start: u32::from(info.hsync_start),
            hsync_end: u32::from(info.hsync_end),
            htotal: u32::from(info.htotal),
            hskew: u32::from(info.hskew),
            vsync_start: u32::from(info.vsync_start),
            vsync_end: u32::from(info.vsync_end),
            vtotal: u32::from(info.vtotal),
            flags: u32::from(info.mode_flags),
        }
    }

    /// The exact refresh rate in hertz computed from the timings
    /// (pixel clock / (htotal * vtotal), with the kernel's interlace and double-scan rules).
    pub fn refresh_hz(&self) -> f64 {
        if self.htotal == 0 || self.vtotal == 0 {
            return 0.0;
        }
        let mut hz = self.dot_clock_hz as f64 / (f64::from(self.htotal) * f64::from(self.vtotal));
        if self.flags & Self::FLAG_INTERLACE != 0 {
            hz *= 2.0;
        }
        if self.flags & Self::FLAG_DOUBLE_SCAN != 0 {
            hz /= 2.0;
        }
        hz
    }

    /// The refresh rate in millihertz, rounded to nearest, which is how Vulkan's
    /// `VkDisplayModeParametersKHR::refreshRate` expresses it.
    pub fn refresh_millihertz(&self) -> u32 {
        (self.refresh_hz() * 1000.0 + 0.5).floor() as u32
    }
}

impl fmt::Display for ModeTimings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}x{} @ {:.4} Hz ({} mHz)  clock {:.3} MHz  h {} {} {} {}  v {} {} {} {}  flags 0x{:x}",
            self.width,
            self.height,
            self.refresh_hz(),
            self.refresh_millihertz(),
            self.dot_clock_hz as f64 / 1e6,
            self.width,
            self.hsync_start,
            self.hsync_end,
            self.htotal,
            self.height,
            self.vsync_start,
            self.vsync_end,
            self.vtotal,
            self.flags
        )
    }
}

/// Who made the display behind an output and what it is, from its EDID (the RandR
/// output property `EDID`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EdidIdentity {
    /// The three-letter manufacturer id (EDID bytes 8 and 9).
    pub manufacturer: String,
    /// The product code (EDID bytes 10 and 11, little-endian).
    pub product_code: u16,
    /// The text of the monitor name descriptor, if there is one.
    pub monitor_name: Option<String>,
}

impl EdidIdentity {
    /// Reads the identity from an EDID base block; `None` when it is not one.
    pub fn parse(edid: &[u8]) -> Option<Self> {
        if edid.len() < 128 || edid[..8] != [0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00] {
            return None;
        }
        let id = u16::from_be_bytes([edid[8], edid[9]]);
        let manufacturer: String = [10, 5, 0].iter().map(|shift| char::from(b'@' + ((id >> shift) & 0x1f) as u8)).collect();
        let product_code = u16::from_le_bytes([edid[10], edid[11]]);
        let monitor_name = (0..4).find_map(|i| {
            let d = &edid[54 + 18 * i..72 + 18 * i];
            (d[..3] == [0, 0, 0] && d[3] == 0xfc).then(|| {
                let text = &d[5..18];
                let end = text.iter().position(|&b| b == 0x0a).unwrap_or(text.len());
                String::from_utf8_lossy(&text[..end]).trim().to_string()
            })
        });
        Some(Self { manufacturer, product_code, monitor_name })
    }
}

impl fmt::Display for EdidIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {:04x}", self.manufacturer, self.product_code)?;
        if let Some(name) = &self.monitor_name {
            write!(f, " \"{name}\"")?;
        }
        Ok(())
    }
}

/// One RandR output and what is known about it.
#[derive(Clone, Debug)]
pub struct OutputDescription {
    /// The RandR output name, for example `HDMI-1`.
    pub name: String,
    /// The RandR output id.
    pub output_id: u32,
    /// The kernel DRM connector id (RandR property `CONNECTOR_ID`), if the server reports one.
    pub connector_id: Option<u32>,
    /// Whether the output carries the RandR property `non-desktop` = 1 (a headset panel).
    pub non_desktop: bool,
    /// Whether RandR reports the output as connected. The X server may report a
    /// non-desktop output as disconnected (it hides such outputs from clients that do not
    /// speak RandR 1.6), so this is not used to find the headset: `non_desktop` is.
    pub connected: bool,
    /// The CRTC currently driving this output (0 if none).
    pub current_crtc: u32,
    /// The CRTCs that can drive this output.
    pub possible_crtcs: Vec<u32>,
    /// All modes of the output, preferred ones first.
    pub modes: Vec<ModeTimings>,
    /// How many entries at the start of `modes` are preferred modes.
    pub num_preferred: usize,
    /// What its EDID says, if the server reports one that can be read.
    pub edid: Option<EdidIdentity>,
}

impl OutputDescription {
    /// The mode used when no mode is requested: the first preferred mode, or else the
    /// largest mode with the highest refresh rate.
    pub fn default_mode(&self) -> Option<&ModeTimings> {
        if self.num_preferred > 0 {
            return self.modes.first();
        }
        self.modes.iter().max_by(|a, b| {
            (u64::from(a.width) * u64::from(a.height), a.refresh_millihertz())
                .cmp(&(u64::from(b.width) * u64::from(b.height), b.refresh_millihertz()))
        })
    }

    /// Picks the mode matching `request`, or the default mode when `request` is `None`.
    pub fn select_mode(&self, request: Option<&ModeRequest>) -> Result<&ModeTimings, DisplayError> {
        let Some(request) = request else {
            return self.default_mode().ok_or_else(|| {
                DisplayError::ModeNotFound(format!("output {} reports no modes", self.name))
            });
        };
        let candidates = self
            .modes
            .iter()
            .filter(|m| m.width == request.width && m.height == request.height);
        let chosen = match request.refresh_hz {
            None => candidates.max_by_key(|m| m.refresh_millihertz()),
            Some(hz) => candidates
                .filter(|m| (m.refresh_hz() - hz).abs() < 0.5)
                .min_by(|a, b| (a.refresh_hz() - hz).abs().total_cmp(&(b.refresh_hz() - hz).abs())),
        };
        chosen.ok_or_else(|| {
            DisplayError::ModeNotFound(format!("output {} has no mode {request}", self.name))
        })
    }
}

/// A requested display mode, parsed from `WxH` or `WxH@Hz` (for example `2880x1600@90`).
#[derive(Clone, Debug, PartialEq)]
pub struct ModeRequest {
    /// Requested width in pixels.
    pub width: u32,
    /// Requested height in pixels.
    pub height: u32,
    /// Requested refresh rate in hertz; `None` picks the highest one available.
    pub refresh_hz: Option<f64>,
}

impl fmt::Display for ModeRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.refresh_hz {
            Some(hz) => write!(f, "{}x{}@{hz}", self.width, self.height),
            None => write!(f, "{}x{}", self.width, self.height),
        }
    }
}

impl FromStr for ModeRequest {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let bad = || format!("bad mode '{s}': expected WxH or WxH@Hz, for example 2880x1600@90");
        let (size, hz) = match s.split_once('@') {
            Some((size, hz)) => (size, Some(hz.trim().parse::<f64>().map_err(|_| bad())?)),
            None => (s, None),
        };
        let (w, h) = size.split_once(['x', 'X']).ok_or_else(bad)?;
        let width = w.trim().parse::<u32>().map_err(|_| bad())?;
        let height = h.trim().parse::<u32>().map_err(|_| bad())?;
        if width == 0 || height == 0 || hz.is_some_and(|hz| !(hz > 0.0 && hz.is_finite())) {
            return Err(bad());
        }
        Ok(Self { width, height, refresh_hz: hz })
    }
}

/// Which output to use.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum OutputSelector {
    /// The first output with the RandR property `non-desktop` = 1.
    #[default]
    FirstNonDesktop,
    /// The output with this RandR name (for example `HDMI-1`), desktop or not.
    Name(String),
    /// The first output whose EDID matches (a headset profile's `display.output.edid`):
    /// the manufacturer, and the product code and monitor name where given.
    Edid {
        /// The three-letter manufacturer id.
        manufacturer: String,
        /// The product code, if it must match.
        product_code: Option<u16>,
        /// The monitor name, if it must match.
        monitor_name: Option<String>,
    },
}

impl OutputSelector {
    /// Whether `output` is the one this selector means (for `FirstNonDesktop`: any
    /// non-desktop output).
    pub fn matches(&self, output: &OutputDescription) -> bool {
        match self {
            Self::FirstNonDesktop => output.non_desktop,
            Self::Name(name) => &output.name == name,
            Self::Edid { manufacturer, product_code, monitor_name } => output.edid.as_ref().is_some_and(|e| {
                &e.manufacturer == manufacturer
                    && product_code.is_none_or(|p| p == e.product_code)
                    && monitor_name.as_ref().is_none_or(|n| e.monitor_name.as_ref() == Some(n))
            }),
        }
    }
}

impl OutputSelector {
    pub(crate) fn pick<'a>(
        &self,
        outputs: &'a [OutputDescription],
    ) -> Result<&'a OutputDescription, DisplayError> {
        match self {
            Self::FirstNonDesktop => outputs.iter().find(|o| o.non_desktop).ok_or_else(|| {
                DisplayError::OutputNotFound(
                    "no output has non-desktop = 1 (is the headset plugged in?)".into(),
                )
            }),
            Self::Name(name) => outputs
                .iter()
                .find(|o| &o.name == name)
                .ok_or_else(|| DisplayError::OutputNotFound(format!("no output named {name}"))),
            Self::Edid { .. } => outputs.iter().find(|o| self.matches(o)).ok_or_else(|| {
                let seen: Vec<String> = outputs
                    .iter()
                    .filter(|o| o.edid.is_some() || o.non_desktop)
                    .map(|o| {
                        format!(
                            "{}{}: {}",
                            o.name,
                            if o.non_desktop { " (non-desktop)" } else { "" },
                            o.edid.as_ref().map_or("no EDID".to_string(), |e| e.to_string())
                        )
                    })
                    .collect();
                DisplayError::OutputNotFound(format!(
                    "no output shows the headset's EDID ({self:?}); outputs: {} (is the headset plugged in?)",
                    if seen.is_empty() { "none with an EDID".to_string() } else { seen.join("; ") }
                ))
            }),
        }
    }
}

/// An X connection with RandR 1.6 checked, plus the root window of its screen.
pub(crate) struct RandrConnection {
    pub(crate) conn: RustConnection,
    pub(crate) root: xproto::Window,
}

impl RandrConnection {
    pub(crate) fn open() -> Result<Self, DisplayError> {
        let (conn, screen) = x11rb::connect(None)?;
        let root = conn
            .setup()
            .roots
            .get(screen)
            .ok_or_else(|| DisplayError::X11(format!("X screen {screen} does not exist")))?
            .root;
        if conn
            .extension_information(randr::X11_EXTENSION_NAME)?
            .is_none()
        {
            return Err(DisplayError::RandrUnsupported("the X server has no RandR extension".into()));
        }
        let version = conn.randr_query_version(1, 6)?.reply()?;
        if (version.major_version, version.minor_version) < (1, 6) {
            return Err(DisplayError::RandrUnsupported(format!(
                "the X server speaks RandR {}.{}, leasing needs 1.6",
                version.major_version, version.minor_version
            )));
        }
        Ok(Self { conn, root })
    }

    fn atom(&self, name: &str) -> Result<Option<xproto::Atom>, DisplayError> {
        let atom = self.conn.intern_atom(true, name.as_bytes())?.reply()?.atom;
        Ok((atom != x11rb::NONE).then_some(atom))
    }

    fn edid_property(&self, output: randr::Output, atom: Option<xproto::Atom>) -> Result<Option<EdidIdentity>, DisplayError> {
        let Some(atom) = atom else { return Ok(None) };
        // The base block is all that is read: 128 bytes are 32 units of 32 bits.
        let reply = self.conn.randr_get_output_property(output, atom, xproto::AtomEnum::ANY, 0, 32, false, false)?.reply()?;
        Ok((reply.format == 8).then(|| EdidIdentity::parse(&reply.data)).flatten())
    }

    fn integer_property(&self, output: randr::Output, atom: Option<xproto::Atom>) -> Result<Option<u32>, DisplayError> {
        let Some(atom) = atom else { return Ok(None) };
        let reply = self
            .conn
            .randr_get_output_property(output, atom, xproto::AtomEnum::ANY, 0, 1, false, false)?
            .reply()?;
        // 32-bit property data arrives in the client's (native) byte order.
        Ok((reply.format == 32)
            .then(|| reply.data.first_chunk::<4>().map(|b| u32::from_ne_bytes(*b)))
            .flatten())
    }

    /// Reads every output with its modes and properties.
    pub(crate) fn outputs(&self) -> Result<(Vec<OutputDescription>, xproto::Timestamp), DisplayError> {
        let resources = self.conn.randr_get_screen_resources_current(self.root)?.reply()?;
        let mut names = resources.names.as_slice();
        let mut all_modes = Vec::with_capacity(resources.modes.len());
        for info in &resources.modes {
            let len = usize::from(info.name_len).min(names.len());
            let (name, rest) = names.split_at(len);
            names = rest;
            all_modes.push(ModeTimings::from_randr(info, String::from_utf8_lossy(name).into_owned()));
        }
        let connector_atom = self.atom("CONNECTOR_ID")?;
        let non_desktop_atom = self.atom("non-desktop")?;
        let edid_atom = self.atom("EDID")?;
        let mut outputs = Vec::with_capacity(resources.outputs.len());
        for &output in &resources.outputs {
            let info = self.conn.randr_get_output_info(output, resources.config_timestamp)?.reply()?;
            let modes = info
                .modes
                .iter()
                .filter_map(|id| all_modes.iter().find(|m| m.id == *id).cloned())
                .collect();
            outputs.push(OutputDescription {
                name: String::from_utf8_lossy(&info.name).into_owned(),
                output_id: output,
                connector_id: self.integer_property(output, connector_atom)?,
                non_desktop: self.integer_property(output, non_desktop_atom)? == Some(1),
                connected: info.connection == randr::Connection::CONNECTED,
                current_crtc: info.crtc,
                possible_crtcs: info.crtcs.clone(),
                modes,
                num_preferred: usize::from(info.num_preferred),
                edid: self.edid_property(output, edid_atom)?,
            });
        }
        Ok((outputs, resources.config_timestamp))
    }

    /// Picks a CRTC that can drive `output` and drives no other output right now.
    pub(crate) fn free_crtc(
        &self,
        output: &OutputDescription,
        timestamp: xproto::Timestamp,
    ) -> Result<u32, DisplayError> {
        let mut candidates = output.possible_crtcs.clone();
        // A CRTC already attached to this very output (and nothing else) is the natural choice.
        if output.current_crtc != 0 {
            candidates.retain(|c| *c != output.current_crtc);
            candidates.insert(0, output.current_crtc);
        }
        for crtc in candidates {
            let info = self.conn.randr_get_crtc_info(crtc, timestamp)?.reply()?;
            let only_ours = info.outputs.iter().all(|o| *o == output.output_id);
            if only_ours && (info.outputs.is_empty() || crtc == output.current_crtc) {
                return Ok(crtc);
            }
        }
        Err(DisplayError::NoFreeCrtc(format!(
            "every CRTC that can drive {} is in use by a desktop output",
            output.name
        )))
    }
}

/// Lists every RandR output with its modes, without leasing or changing anything.
pub fn list_outputs() -> Result<Vec<OutputDescription>, DisplayError> {
    Ok(RandrConnection::open()?.outputs()?.0)
}

/// The kernel's view of a DRM connector, read from `/sys/class/drm`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KernelConnectorState {
    /// The sysfs directory name, for example `card0-HDMI-A-1`.
    pub sysfs_name: String,
    /// `status`: `connected`, `disconnected` or `unknown`.
    pub status: String,
    /// `enabled`: `enabled` when the connector is bound to an active CRTC, else `disabled`.
    pub enabled: String,
    /// `dpms`: `On`, `Off`, `Standby` or `Suspend`.
    pub dpms: String,
}

impl fmt::Display for KernelConnectorState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: status={} enabled={} dpms={}",
            self.sysfs_name, self.status, self.enabled, self.dpms
        )
    }
}

/// Reads the kernel's state of the connector with this id from sysfs, if it can be found.
pub fn kernel_connector_state(connector_id: u32) -> Option<KernelConnectorState> {
    kernel_connector_state_in(Path::new("/sys/class/drm"), connector_id)
}

fn kernel_connector_state_in(root: &Path, connector_id: u32) -> Option<KernelConnectorState> {
    let read = |dir: &Path, file: &str| {
        std::fs::read_to_string(dir.join(file)).map(|s| s.trim().to_owned())
    };
    std::fs::read_dir(root).ok()?.flatten().find_map(|entry| {
        let dir = entry.path();
        let id = read(&dir, "connector_id").ok()?.parse::<u32>().ok()?;
        (id == connector_id).then(|| KernelConnectorState {
            sysfs_name: entry.file_name().to_string_lossy().into_owned(),
            status: read(&dir, "status").unwrap_or_default(),
            enabled: read(&dir, "enabled").unwrap_or_default(),
            dpms: read(&dir, "dpms").unwrap_or_default(),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Odyssey's native 90 Hz mode as the X server on the development machine reports it.
    fn odyssey_90() -> ModeTimings {
        ModeTimings {
            id: 0x542,
            name: "2880x1600".into(),
            width: 2880,
            height: 1600,
            dot_clock_hz: 449_600_000,
            hsync_start: 2994,
            hsync_end: 3026,
            htotal: 3076,
            hskew: 0,
            vsync_start: 1610,
            vsync_end: 1612,
            vtotal: 1624,
            flags: 0xa,
        }
    }

    #[test]
    fn refresh_of_native_modes_matches_vulkan_millihertz() {
        let m90 = odyssey_90();
        assert!((m90.refresh_hz() - 90.002_378).abs() < 1e-5);
        assert_eq!(m90.refresh_millihertz(), 90002);
        let m60 = ModeTimings { dot_clock_hz: 299_720_000, ..odyssey_90() };
        assert_eq!(m60.refresh_millihertz(), 59999);
    }

    #[test]
    fn interlace_and_double_scan_adjust_refresh() {
        let base = odyssey_90();
        let interlaced = ModeTimings { flags: ModeTimings::FLAG_INTERLACE, ..base.clone() };
        let doubled = ModeTimings { flags: ModeTimings::FLAG_DOUBLE_SCAN, ..base.clone() };
        assert!((interlaced.refresh_hz() - 2.0 * base.refresh_hz()).abs() < 1e-9);
        assert!((doubled.refresh_hz() - 0.5 * base.refresh_hz()).abs() < 1e-9);
    }

    #[test]
    fn mode_request_parses() {
        assert_eq!(
            "2880x1600@90".parse::<ModeRequest>(),
            Ok(ModeRequest { width: 2880, height: 1600, refresh_hz: Some(90.0) })
        );
        assert_eq!(
            "1280x720".parse::<ModeRequest>(),
            Ok(ModeRequest { width: 1280, height: 720, refresh_hz: None })
        );
        assert!("2880x".parse::<ModeRequest>().is_err());
        assert!("2880x1600@-3".parse::<ModeRequest>().is_err());
        assert!("0x1600".parse::<ModeRequest>().is_err());
    }

    #[test]
    fn mode_selection_prefers_preferred_and_nearest_refresh() {
        let m90 = odyssey_90();
        let m60 = ModeTimings { id: 0x543, dot_clock_hz: 299_720_000, ..odyssey_90() };
        let output = OutputDescription {
            name: "HDMI-1".into(),
            output_id: 1,
            connector_id: Some(250),
            non_desktop: true,
            connected: false,
            current_crtc: 0,
            possible_crtcs: vec![1, 2],
            modes: vec![m90.clone(), m60.clone()],
            num_preferred: 1,
            edid: None,
        };
        assert_eq!(output.select_mode(None).unwrap().id, m90.id);
        let at60 = "2880x1600@60".parse().unwrap();
        assert_eq!(output.select_mode(Some(&at60)).unwrap().id, m60.id);
        let any = "2880x1600".parse().unwrap();
        assert_eq!(output.select_mode(Some(&any)).unwrap().id, m90.id);
        let missing = "2880x1600@75".parse().unwrap();
        assert!(output.select_mode(Some(&missing)).is_err());
    }

    /// The base EDID block of the development Samsung HMD Odyssey, as the X server
    /// reports it (RandR output property EDID).
    const ODYSSEY_EDID: &str = "00ffffffffffff004ca34a1400000000011b0103800000780a0dc9a057479827\
        12484c00000001010101010101010101010101010101a0af40c4b04018607220\
        a2004040b6000018147540c4b04018607220a2004040b6000018000000fc0053\
        45433134344120202020200a000000fd00146405ff35000a2020202020200186";

    #[test]
    fn the_edid_identity_is_read() {
        let bytes: Vec<u8> = (0..ODYSSEY_EDID.len()).step_by(2).map(|i| u8::from_str_radix(&ODYSSEY_EDID[i..i + 2], 16).unwrap()).collect();
        let id = EdidIdentity::parse(&bytes).unwrap();
        assert_eq!(id, EdidIdentity { manufacturer: "SEC".into(), product_code: 0x144a, monitor_name: Some("SEC144A".into()) });
        assert!(EdidIdentity::parse(&bytes[..100]).is_none());
        let mut output = OutputDescription {
            name: "HDMI-1".into(),
            output_id: 1,
            connector_id: None,
            non_desktop: true,
            connected: false,
            current_crtc: 0,
            possible_crtcs: vec![],
            modes: vec![],
            num_preferred: 0,
            edid: Some(id),
        };
        let selector = |code: Option<u16>, name: Option<&str>| OutputSelector::Edid {
            manufacturer: "SEC".into(),
            product_code: code,
            monitor_name: name.map(String::from),
        };
        assert!(selector(Some(0x144a), Some("SEC144A")).matches(&output));
        assert!(selector(None, Some("SEC144A")).matches(&output));
        assert!(!selector(Some(0x144b), None).matches(&output));
        assert!(selector(None, None).pick(std::slice::from_ref(&output)).is_ok());
        output.edid = None;
        let e = selector(None, None).pick(std::slice::from_ref(&output)).unwrap_err().to_string();
        assert!(e.contains("HDMI-1 (non-desktop): no EDID"), "{e}");
    }

    #[test]
    fn missing_sysfs_root_gives_none() {
        assert_eq!(kernel_connector_state_in(Path::new("/nonexistent-drm-root"), 250), None);
    }
}
