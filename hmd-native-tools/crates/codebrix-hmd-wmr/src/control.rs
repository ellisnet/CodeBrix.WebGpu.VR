// That a WMR headset has a model-specific companion (control) device next to the
// HoloLens Sensors device, and the command-list form of its activation and screen
// commands, follow Monado (https://gitlab.freedesktop.org/monado/monado), commit
// af5f17c441edfd145ceabe02d36177ecdf19de5f, file src/xrt/drivers/wmr/wmr_hmd.c
// (headset_map, control_read_packets, wmr_hmd_activate_odyssey_plus,
// wmr_hmd_screen_enable_odyssey_plus; Copyright 2018, Philipp Zabel; 2020-2021,
// N Madsen; 2020-2023, Collabora, Ltd.), licensed under the Boost Software License 1.0
// (BSL-1.0). See THIRD-PARTY-NOTICES.txt in the workspace root. The facts of each model
// (identifiers, report layouts, command bytes) are in its headset profile.

//! The model's companion (control) device, spoken to as its headset profile says.
//!
//! A WMR headset is recognised by its control device's USB identifiers
//! (`headset.controlDevice` of the profile); the motion sensor and cameras are on the
//! family's sensor device. The control device's input reports are decoded from the
//! profile's report map ([`decode_control_report`]: volume buttons, wear sensor,
//! lens-separation dial, a status report), and the lens-separation dial's raw value is
//! turned into a distance by the range the device's own HID report descriptor declares
//! or the profile's ([`lens_separation_scale`]). The activation and screen commands are
//! command lists of the profile, run by the driver.

use codebrix_hmd_core::LensSeparationScale;
use codebrix_hmd_profile::{ControlReports, LensSeparationReport};

/// A decoded input report from a control device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlReport {
    /// The wear (proximity) sensor and/or the lens-separation dial, as far as the report
    /// carries them.
    PresenceIpd {
        /// Raw wear-sensor value (non-zero while worn).
        proximity: Option<u8>,
        /// Raw lens-separation value.
        ipd: Option<u16>,
    },
    /// State of the volume buttons.
    VolumeButtons {
        /// Volume up held.
        up: bool,
        /// Volume down held.
        down: bool,
    },
    /// A device status report (not decoded further).
    Status,
    /// A report the profile does not describe.
    Unknown,
}

/// Reads `bits` bits, little-endian, from `byte` on; `None` when the report is too short.
fn field(report: &[u8], byte: usize, bits: u32) -> Option<u16> {
    let bytes = report.get(byte..byte + (bits as usize).div_ceil(8))?;
    let value = bytes.iter().rev().fold(0u32, |v, b| (v << 8) | u32::from(*b));
    Some((value & ((1u32 << bits) - 1)) as u16)
}

/// Decodes an input report from the control device (report number first) by the
/// profile's report map. A field is decoded when the report has its number and at least
/// its length; volume buttons are tried first, then the wear sensor and lens-separation
/// dial (which may share a report), then the status report.
pub fn decode_control_report(reports: &ControlReports, report: &[u8]) -> ControlReport {
    let Some(&id) = report.first() else { return ControlReport::Unknown };
    if let Some(v) = &reports.volume_buttons
        && v.report_id == id
        && report.len() >= v.length
    {
        return ControlReport::VolumeButtons { up: report[v.up.byte] & v.up.mask != 0, down: report[v.down.byte] & v.down.mask != 0 };
    }
    let proximity = reports.wear_sensor.filter(|w| w.report_id == id && report.len() >= w.length).map(|w| report[w.byte]);
    let ipd = reports.lens_separation.filter(|l| l.report_id == id && report.len() >= l.length).and_then(|l| field(report, l.byte, l.bits));
    if proximity.is_some() || ipd.is_some() {
        return ControlReport::PresenceIpd { proximity, ipd };
    }
    if reports.status_report_id == Some(id) {
        return ControlReport::Status;
    }
    ControlReport::Unknown
}

/// How the lens-separation dial's raw value maps to the distance between the lenses.
///
/// From the control device's report descriptor when it declares the profile's field
/// (an input field of the report, at the profile's bit offset and width) with a usable
/// logical range and a positive physical range: the logical range is the raw range and
/// the physical range, read as micrometres, the distance (descriptors declare no unit
/// for it; micrometres is the profile's interpretation). The profile's own range when it
/// gives one: first with `preferDescriptor` false, as the fallback with true. `None` when
/// neither is available (the raw value is still reported).
pub fn lens_separation_scale(report: &LensSeparationReport, descriptor: Option<&[u8]>) -> Option<LensSeparationScale> {
    let max_raw = (1i64 << report.bits) - 1;
    let from_descriptor = || {
        descriptor
            .and_then(|d| {
                codebrix_hmd_hidraw::declared_fields(d).into_iter().find(|f| {
                    f.kind == codebrix_hmd_hidraw::ReportKind::Input
                        && f.id == report.report_id
                        && f.bit_offset as usize == (report.byte - 1) * 8
                        && f.bit_size == report.bits
                })
            })
            .filter(|f| {
                (0..=max_raw).contains(&i64::from(f.logical_min))
                    && (0..=max_raw).contains(&i64::from(f.logical_max))
                    && f.logical_min != f.logical_max
                    && f.physical_min > 0
                    && f.physical_max > 0
            })
            .map(|f| LensSeparationScale {
                raw_min: f.logical_min as u16,
                raw_max: f.logical_max as u16,
                min_metres: f64::from(f.physical_min) / 1e6,
                max_metres: f64::from(f.physical_max) / 1e6,
            })
    };
    if report.prefer_descriptor { from_descriptor().or(report.range) } else { report.range.or_else(from_descriptor) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use codebrix_hmd_profile::testing;

    fn odyssey_reports() -> ControlReports {
        testing::odyssey().headset.control_reports
    }

    #[test]
    fn odyssey_control_reports_are_decoded() {
        let reports = odyssey_reports();
        assert_eq!(decode_control_report(&reports, &[0x01, 0x02]), ControlReport::VolumeButtons { up: false, down: true });
        assert_eq!(
            decode_control_report(&reports, &[0x02, 0x01, 0x40, 0xf7]),
            ControlReport::PresenceIpd { proximity: Some(1), ipd: Some(0x0740) }
        );
        assert_eq!(decode_control_report(&reports, &[0x05, 0, 1, 1, 0, 0, 0, 0, 0, 0, 0]), ControlReport::Status);
        assert_eq!(decode_control_report(&reports, &[0xa0, 1, 2]), ControlReport::Unknown);
        assert_eq!(decode_control_report(&reports, &[0x02, 0x01, 0x40]), ControlReport::Unknown, "too short for its fields");
        assert_eq!(decode_control_report(&reports, &[]), ControlReport::Unknown);
    }

    /// Report descriptor of the Samsung HMD Odyssey (2017) companion device
    /// (04e8:7310), as read from the device.
    const ODYSSEY_CONTROL_DESCRIPTOR: [u8; 117] = [
        0x06, 0x01, 0xff, 0x09, 0x01, 0xa1, 0x01, 0x85, 0xa0, 0x15, 0x00, 0x25, 0xff, 0x19,
        0x00, 0x29, 0xff, 0x95, 0x3f, 0x75, 0x08, 0x81, 0x02, 0x19, 0x00, 0x29, 0xff, 0x95,
        0x3f, 0x75, 0x08, 0x91, 0x20, 0xc0, 0x05, 0x0c, 0x09, 0x01, 0xa1, 0x01, 0x85, 0x01,
        0x15, 0x00, 0x25, 0x01, 0x09, 0xe9, 0x09, 0xea, 0x75, 0x01, 0x95, 0x02, 0x81, 0x06,
        0x95, 0x06, 0x81, 0x07, 0xc0, 0x06, 0x00, 0xff, 0x09, 0x01, 0xa1, 0x00, 0x85, 0x02,
        0x05, 0x20, 0x0a, 0xb1, 0x04, 0x15, 0x00, 0x25, 0x01, 0x75, 0x08, 0x95, 0x01, 0x81,
        0x03, 0x05, 0x03, 0x09, 0x22, 0x37, 0x6b, 0xe8, 0x00, 0x00, 0x47, 0x17, 0x1a, 0x01,
        0x00, 0x15, 0x00, 0x26, 0x40, 0x07, 0x75, 0x0c, 0x95, 0x01, 0x81, 0x22, 0x75, 0x04,
        0x95, 0x01, 0x81, 0x07, 0xc0,
    ];

    #[test]
    fn lens_separation_scale_comes_from_the_descriptor_and_matches_the_profile() {
        let lens = odyssey_reports().lens_separation.unwrap();
        let declared = lens.range.unwrap();
        // The profile's range is exactly what the device's descriptor declares.
        assert_eq!(lens_separation_scale(&lens, Some(&ODYSSEY_CONTROL_DESCRIPTOR)), Some(declared));
        // Without a descriptor, or with one that lacks the field, the profile's range is used.
        assert_eq!(lens_separation_scale(&lens, None), Some(declared));
        assert_eq!(lens_separation_scale(&lens, Some(&ODYSSEY_CONTROL_DESCRIPTOR[..60])), Some(declared));
        // A changed physical range in the descriptor is followed...
        let mut other = ODYSSEY_CONTROL_DESCRIPTOR;
        other[90] = 0x6c; // physical minimum 59500
        assert!((lens_separation_scale(&lens, Some(&other)).unwrap().min_metres - 0.0595).abs() < 1e-12);
        // ... unless the profile prefers its own range.
        let own = LensSeparationReport { prefer_descriptor: false, ..lens };
        assert_eq!(lens_separation_scale(&own, Some(&other)), Some(declared));
        // No range anywhere: none.
        assert_eq!(lens_separation_scale(&LensSeparationReport { range: None, ..lens }, None), None);
    }

    #[test]
    fn raw_ipd_values_convert_to_millimetres() {
        let scale = odyssey_reports().lens_separation.unwrap().range.unwrap();
        let mm = |raw: u16| scale.metres(raw) * 1000.0;
        // End points of the declared range.
        assert!((mm(0) - 59.499).abs() < 1e-9);
        assert!((mm(1856) - 72.215).abs() < 1e-9);
        // The dial's end stops measured on the development headset.
        assert!((mm(181) - 60.739).abs() < 1e-3, "{}", mm(181));
        assert!((mm(1768) - 71.612).abs() < 1e-3, "{}", mm(1768));
        let ControlReport::PresenceIpd { ipd: Some(raw), .. } = decode_control_report(&odyssey_reports(), &[0x02, 0x00, 0xb5, 0x00]) else {
            panic!("not decoded");
        };
        assert_eq!(raw, 181);
    }

    #[test]
    fn a_reference_style_report_map_decodes_both_forms() {
        // The paper profile's map (Monado's layout): report 1 with the proximity byte, and
        // a 16-bit lens value only in its 4-byte form.
        let reports = ControlReports {
            wear_sensor: Some(codebrix_hmd_profile::WearSensorReport { report_id: 1, length: 2, byte: 1 }),
            lens_separation: Some(LensSeparationReport { report_id: 1, length: 4, byte: 2, bits: 16, range: None, prefer_descriptor: true }),
            ..ControlReports::default()
        };
        assert_eq!(decode_control_report(&reports, &[1, 1]), ControlReport::PresenceIpd { proximity: Some(1), ipd: None });
        assert_eq!(decode_control_report(&reports, &[1, 0, 0x34, 0x12]), ControlReport::PresenceIpd { proximity: Some(0), ipd: Some(0x1234) });
    }
}
