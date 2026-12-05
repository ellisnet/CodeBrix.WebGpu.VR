//! The udev rules a profile's devices need, generated from its identifiers.
//!
//! Without them an ordinary user cannot open the headset's HID devices, the sensor
//! device's USB interface (the camera commands) or the controllers, and the desktop takes
//! the controllers and the headset's own buttons for its input devices. The rules grant
//! access to the user at the local seat (`TAG+="uaccess"`) and mark input devices for
//! libinput to ignore (`ENV{LIBINPUT_IGNORE_DEVICE}="1"`). Installing them is always the
//! user's own action (it needs administrator rights); nothing here runs as root.

use std::fmt::Write as _;

use crate::{ControllerConnection, DeviceId, HeadsetProfile};

/// The text of the udev rules file for `profile`.
///
/// The rules, in this order: hidraw access to the control device and to the sensor
/// device; raw USB access to the sensor device when the profile names a camera command
/// channel (the exposure commands go there); hidraw access to each Bluetooth controller
/// model; then the desktop told to ignore the input devices of the controllers and of
/// every headset device marked `hideInputFromDesktop`. Controller models are sorted by
/// identifier so the output does not depend on the order of preference in the profile.
pub fn udev_rules(profile: &HeadsetProfile) -> String {
    let mut s = String::new();
    let h = &profile.headset;
    // (Writing to a String cannot fail.)
    let _ = writeln!(s, "# {}: access for the user at the local seat.", profile.name);
    let _ = writeln!(
        s,
        "# Generated from the headset profile \"{}\" by `hmd-tool udev-rules`; change the profile, not",
        profile.id
    );
    let _ = writeln!(s, "# this file, and generate it again.");
    for device in [&h.control_device, &h.sensor_device] {
        let _ = writeln!(s, "# {} ({})", description(device), device.usb_id());
        let _ = writeln!(
            s,
            "KERNEL==\"hidraw*\", SUBSYSTEM==\"hidraw\", ATTRS{{idVendor}}==\"{:04x}\", ATTRS{{idProduct}}==\"{:04x}\", TAG+=\"uaccess\"",
            device.vendor_id, device.product_id
        );
    }
    if profile.cameras.is_some() {
        let _ = writeln!(s, "# {}: raw USB access, for the tracking cameras' commands", h.sensor_device.usb_id());
        let _ = writeln!(
            s,
            "SUBSYSTEM==\"usb\", ENV{{DEVTYPE}}==\"usb_device\", ATTR{{idVendor}}==\"{:04x}\", ATTR{{idProduct}}==\"{:04x}\", TAG+=\"uaccess\"",
            h.sensor_device.vendor_id, h.sensor_device.product_id
        );
    }
    let mut controllers: Vec<&DeviceId> = match &profile.controllers {
        Some(c) if c.connection == ControllerConnection::Bluetooth => c.models.iter().map(|m| &m.device).collect(),
        _ => Vec::new(),
    };
    controllers.sort_by_key(|d| (d.vendor_id, d.product_id));
    if !controllers.is_empty() {
        let names: Vec<String> = controllers.iter().map(|d| format!("{} {}", d.usb_id(), description(d))).collect();
        let _ = writeln!(s, "# Motion controllers over Bluetooth ({})", names.join(", "));
        for d in &controllers {
            let _ = writeln!(
                s,
                "KERNEL==\"hidraw*\", SUBSYSTEM==\"hidraw\", KERNELS==\"{:04X}:{:04X}:{:04X}.*\", TAG+=\"uaccess\"",
                d.bus.hid_bus_type(),
                d.vendor_id,
                d.product_id
            );
        }
    }
    let hidden_controllers: Vec<&&DeviceId> = controllers.iter().filter(|d| d.hide_input_from_desktop).collect();
    if !hidden_controllers.is_empty() {
        let _ = writeln!(s, "# Motion controllers: keep the desktop from using them as a pointer/keyboard.");
        let _ = writeln!(s, "# (libinput, which the X server uses for input, skips devices with this property.)");
        for d in hidden_controllers {
            ignore_input(&mut s, d);
        }
    }
    let hidden_headset: Vec<&DeviceId> =
        [Some(&h.control_device), Some(&h.sensor_device), h.audio_device.as_ref()].into_iter().flatten().filter(|d| d.hide_input_from_desktop).collect();
    if !hidden_headset.is_empty() {
        let _ = writeln!(s, "# Headset: keep the desktop from acting on the headset's own buttons.");
        for d in &hidden_headset {
            let _ = writeln!(s, "# {}: {}", d.usb_id(), description(d));
        }
        for d in hidden_headset {
            ignore_input(&mut s, d);
        }
    }
    s
}

fn description(d: &DeviceId) -> &str {
    if d.description.is_empty() { "(no description)" } else { &d.description }
}

fn ignore_input(s: &mut String, d: &DeviceId) {
    let _ = writeln!(
        s,
        "SUBSYSTEM==\"input\", ATTRS{{id/bustype}}==\"{:04x}\", ATTRS{{id/vendor}}==\"{:04x}\", ATTRS{{id/product}}==\"{:04x}\", ENV{{LIBINPUT_IGNORE_DEVICE}}=\"1\"",
        d.bus.hid_bus_type(),
        d.vendor_id,
        d.product_id
    );
}
