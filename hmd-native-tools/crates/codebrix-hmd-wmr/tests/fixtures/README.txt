Test fixtures: real calibration data of one Samsung HMD Odyssey (2017) and its two
motion controllers, used by the tests of this crate (and available to other tests).

  odyssey-headset-calibration.json           the headset's stored configuration (the
                                             JSON part of its configuration block, as
                                             `hmd-tool info` saves it)
  odyssey-controller-left-calibration.json   the left controller's stored calibration
  odyssey-controller-right-calibration.json  the right controller's stored calibration
                                             (as `hmd-tool controllers` and the
                                             recorders save them)

Each file is the device's data byte for byte, except that the serial number in
CalibrationInformation/Metadata/SerialId is replaced by the placeholder
"SERIAL-REMOVED0" (the same length; no parser reads that field).

The headset file is also what the offscreen modes (codebrix-hmd-runtime's offscreen
mode and `hmd-demo --selftest-offscreen`) need to render without a headset: copy it
into the captures folder (see ../../../../README.txt, RUN-TIME OUTPUT FOLDER), or save
your own headset's configuration there under that name.
