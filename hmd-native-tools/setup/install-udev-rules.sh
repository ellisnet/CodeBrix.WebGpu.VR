#!/bin/sh
# Installs the udev rules that let the user at the local seat use the
# Samsung HMD Odyssey (2017) and its motion controllers without root.
# Run it yourself (it asks for sudo); the programs in this workspace never
# need root once the rules are in place.
#
# What 70-odyssey-hmd.rules does, rule by rule (the file is generated from
# the headset profile's device identifiers, in the same order):
#
# * hidraw access, Samsung control device (04e8:7310): screen power,
#   proximity sensor, lens-separation dial.
# * hidraw access, Microsoft "HoloLens Sensors" (045e:0659): the motion
#   sensor and the calibration storage.
# * raw USB access to the HoloLens Sensors device (045e:0659): the camera
#   exposure-and-gain commands go to its bulk endpoint 0x05 on interface 3
#   (the images themselves come through the video node, /dev/videoN, which
#   the video group or the seat already grants).
# * hidraw access, motion controllers over Bluetooth (045e:065b generic,
#   045e:065d Samsung Odyssey): input, motion samples, calibration.
# * LIBINPUT_IGNORE_DEVICE for the controllers' input devices (two lines,
#   one per product id): the kernel also turns each controller into an
#   input device, and without these lines the desktop treats the trackpad
#   and buttons as a mouse and keyboard.
# * LIBINPUT_IGNORE_DEVICE for the headset's own input devices (two lines,
#   USB bus type 0003): 04e8:7310, the headset control device, and
#   04e8:7083, the headset's USB audio device, which also presents a
#   "Consumer Control" input. Without them the desktop takes the headset's
#   volume buttons as volume keys and turns the laptop's default output up
#   and down. The workspace's programs still read the buttons (through
#   hidraw, not the desktop's input system); hmd-demo, which has no sound,
#   does nothing with them but print a line (recentring is both
#   controllers' Windows buttons pressed together). Check after replugging
#   the headset: "xinput list | grep -i -E 'XE700|USB Audio Consumer'"
#   prints nothing.
#
# The controllers:
#
# * They must be paired AND trusted once (bluetoothctl: "pair ADDRESS",
#   then "trust ADDRESS"; put a controller in pairing mode with the button
#   in its battery compartment). From then on they connect by themselves
#   when switched on with their Windows button: the controller starts the
#   connection, the computer does not.
# * The kernel exposes each controller's battery as a power-supply device.
#   Some desktops (Cinnamon, for one) take that for the computer's battery
#   and show a "battery critically low" warning; the desktop's
#   critical-battery action (suspend, hibernate) could then follow. No clean
#   fix is known; setting that action to do nothing while the controllers
#   are in use avoids it.
#
# After installing, unplug and replug the headset and switch the
# controllers off and on again (or reboot) so the rules apply.

set -eu
here=$(dirname "$0")
sudo install -m 0644 "$here/70-odyssey-hmd.rules" /etc/udev/rules.d/70-odyssey-hmd.rules
sudo udevadm control --reload-rules
sudo udevadm trigger
echo "Installed /etc/udev/rules.d/70-odyssey-hmd.rules; replug the headset and reconnect the controllers."
