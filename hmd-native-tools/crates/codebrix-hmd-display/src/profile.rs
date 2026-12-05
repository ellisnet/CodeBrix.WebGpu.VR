//! The display options a headset profile decides.

use codebrix_hmd_profile::{EyeLayout, HeadsetProfile};

use crate::{DisplayOptions, ModeRequest, OutputSelector};

/// How the profile's display output is found: the output whose EDID matches the
/// profile's `display.output.edid`, or, when the profile gives none, the first output
/// marked non-desktop.
pub fn output_selector_for_profile(profile: &HeadsetProfile) -> OutputSelector {
    match &profile.display.output.edid {
        Some(e) => OutputSelector::Edid {
            manufacturer: e.manufacturer.clone(),
            product_code: e.product_code,
            monitor_name: e.monitor_name.clone(),
        },
        None => OutputSelector::FirstNonDesktop,
    }
}

/// `base` with what the profile decides: the output ([`output_selector_for_profile`]),
/// the mode when `base` asks for none (the profile's native mode: its size, and its
/// refresh rate where given, else the highest at that size), how the panel scans out, and
/// the delay from scan-out to light where the profile gives one. The profile's eye layout
/// is the one this display implements (left half of the panel for the left eye).
pub fn options_for_profile(profile: &HeadsetProfile, base: DisplayOptions) -> DisplayOptions {
    let d = &profile.display;
    // The only layout of the schema, and the one the compositor draws.
    match d.eye_layout {
        EyeLayout::SideBySideLeftEyeLeft => {}
    }
    let native = ModeRequest { width: d.native_mode.width, height: d.native_mode.height, refresh_hz: d.native_mode.refresh_hz };
    DisplayOptions {
        output: if base.output == OutputSelector::FirstNonDesktop { output_selector_for_profile(profile) } else { base.output.clone() },
        mode: base.mode.clone().or(Some(native)),
        scanout: d.scanout,
        photon_latency: d.photon_latency_ms.map_or(base.photon_latency, |ms| std::time::Duration::from_secs_f64(ms / 1000.0)),
        ..base
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use codebrix_hmd_core::PanelScanout;

    #[test]
    fn the_odyssey_profile_chooses_its_output_mode_and_scanout() {
        let profile = codebrix_hmd_profile::testing::odyssey();
        let o = options_for_profile(&profile, DisplayOptions::default());
        assert_eq!(
            o.output,
            OutputSelector::Edid { manufacturer: "SEC".into(), product_code: Some(0x144a), monitor_name: Some("SEC144A".into()) }
        );
        assert_eq!(o.mode, Some(ModeRequest { width: 2880, height: 1600, refresh_hz: Some(90.0) }));
        assert_eq!(o.scanout, PanelScanout::RollingTopToBottom);
        // A mode or output asked for explicitly wins.
        let asked = DisplayOptions {
            mode: Some("2880x1600@60".parse().unwrap()),
            output: OutputSelector::Name("HDMI-1".into()),
            ..DisplayOptions::default()
        };
        let o = options_for_profile(&profile, asked);
        assert_eq!((o.mode.unwrap().refresh_hz, o.output), (Some(60.0), OutputSelector::Name("HDMI-1".into())));
    }
}
