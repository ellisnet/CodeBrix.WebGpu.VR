# Headset profile schema, version 1

A headset profile is a JSON document that describes one headset MODEL and its motion
controllers: everything that distinguishes that model from the other models of its
PROTOCOL FAMILY. The family is Rust code in the native library (`codebrix-hmd-wmr` for the
Windows Mixed Reality family); a model is a profile. The library refuses to open a headset
without a profile, and nothing in its Rust code names a model.

A profile holds:

- FACTS: device identifiers, report layouts, display and camera facts, the battery scale,
  the measured tracking defaults and quirks of the model;
- COMMAND LISTS: short fixed sequences from a closed vocabulary (no conditions, no loops);
- the NAMES of PROCEDURES: multi-step protocol code that stays in Rust (the read-out of a
  stored calibration, the camera frame layout, the controllers' report layout and LED sync),
  selected and parameterised by the profile. A profile cannot describe a new procedure;
- PROVENANCE of its facts, in a `notes` object (never interpreted).

A profile never holds per-USER settings (eye separation, comfort options, render scale:
those are the user's settings file) and never holds per-DEVICE data that the device supplies
itself (lens model, camera models, sensor calibration, the controllers' LED positions: the
profile names the procedure that reads them). A model that cannot supply its calibration
writes the whole model-independent calibration inline instead (`calibration.source`
`"inline"`, below).

The one reader is `codebrix_hmd_profile::HeadsetProfile::parse` (Rust). The managed side
(`CodeBrix.WebGpu.VR.Core`'s `HeadsetProfile`) reads only the identity fields and passes the
text to the native library unchanged.

Supported model profiles:

| Model | File | Status |
|---|---|---|
| Samsung HMD Odyssey (2017) and its controllers | `src/CodeBrix.WebGpu.VR.SamsungOdyssey/Profiles/samsung-hmd-odyssey.profile.json` (shipped in the `CodeBrix.WebGpu.VR.SamsungOdyssey` package as `profiles/samsung-hmd-odyssey.profile.json`) | supported |

Test fixtures (never shipped): `crates/codebrix-hmd-profile/tests/fixtures/samsung-hmd-odyssey-plus.UNTESTED-paper.profile.json`
is an UNTESTED PAPER PROFILE of the Samsung HMD Odyssey+, written only from the permissively
licensed reference code (Monado and OpenHMD, BSL-1.0) to show which fields a second model of
the family needs and to exercise the loader. IT IS NOT A CLAIM OF SUPPORT: its cameras use
the bulk transport and its controllers the headset tunnel, which this library does not
implement, and every fact the references do not give is left out. The synthetic headset of
the tests (`codebrix_hmd_record::synthetic::profile`) has a profile of its own too.


## Reading rules and versioning

- Every refusal names the JSON path of the offending field (`.` between object keys, `[i]`
  for list entries, for example `cameras.controllerFrames.cycle[1]`) and its class: not
  JSON, missing field, wrong type, out of range, invalid value, unknown procedure, unknown
  value, unsupported protocol family, schema too new, schema too old.
- `schemaVersion` is checked first, then `protocolFamily`: a profile for a newer schema or
  another family is refused for that reason, whatever else it holds.
- A profile with a NEWER `schemaVersion` than the library reads is refused ("schema too
  new": a newer library is needed). An older one is refused too ("schema too old"; version 0
  was the draft skeleton, which no library reads).
- An UNKNOWN FIELD (anywhere, including inside the inline calibration and in
  `tracking.controllerTracking`) is REPORTED as a warning naming its path and otherwise
  ignored: a profile written for a later minor addition still loads. Warnings are printed by
  the tools and returned by the native validation.
- An UNKNOWN NAME in a closed vocabulary (a procedure, a command-list `op`, `scanout`,
  `frameTransport`, ...) is REFUSED: the meaning of an unknown procedure cannot be guessed.
- A name the vocabulary KNOWS but this library does not IMPLEMENT (`frameTransport`
  `"usbBulk"`, `controllers.connection` `"headsetTunnel"`) LOADS: the profile is valid. Opening
  the part it describes is refused with the reason (`hmd-tool profile` lists what this build
  cannot drive).
- A note whose key names no field of the document is a warning.
- Changing the meaning of a field, removing one, or adding a REQUIRED field raises the
  schema version; adding an optional field or a vocabulary word does not.

Identifiers (USB and Bluetooth vendor and product ids, EDID product codes) are strings of
exactly four hexadecimal digits (`"045e"`). Bytes of a command are a string of two-digit
hexadecimal bytes separated by spaces (`"12 01"`, 1 to 64 bytes, report number first).
Report numbers are whole numbers 1 to 255. Byte offsets count from 0 at the report number.


## Top level

| Field | Type | Required | Meaning |
|---|---|---|---|
| `schemaVersion` | whole number | yes | The schema version the document is written in: `1`. |
| `id` | string | yes | Short identifier: 1 to 64 lower-case letters, digits and hyphens, not starting with a hyphen. Used in file names (the offscreen modes' stored calibration is `ID-calibration.json`) and logs. |
| `name` | string | yes | The model's name as shown to people (`"Samsung HMD Odyssey"`). Also read by the managed `HeadsetProfile`. |
| `manufacturer` | string | no | The manufacturer. |
| `model` | string | yes | A longer description of the model and its controllers. |
| `protocolFamily` | string | yes | The protocol family: `"wmr"` (Windows Mixed Reality) is the only one this library implements. Anything else: "unsupported protocol family". Also read by the managed `HeadsetProfile`. |
| `status` | string | yes | `"supported"` (proven on the hardware) or `"untested"` (written from documentation or reference code; not a claim of support). |
| `statusText` | string | no | More about the status. |
| `headset` | object | yes | The headset's devices and how its control device is spoken to. |
| `display` | object | yes | The display. |
| `calibration` | object | yes | Where the headset's calibration comes from. |
| `cameras` | object | no | The tracking cameras (absent: rotation-only tracking). |
| `controllers` | object | no | The motion controllers (absent: none). |
| `tracking` | object | no | Tracking defaults and quirks measured for the model. |
| `notes` | object | no | Provenance: keys are JSON paths of the profile (`"cameras.pixelClockHz"`), values are text. Never interpreted. A profile states for each fact whether it was MEASURED on the model, taken FROM THE REFERENCE DRIVER, INFERRED or CHOSEN, and names the evidence. |


## `headset`

| Field | Type | Required | Meaning |
|---|---|---|---|
| `sensorDevice` | device | yes | The device that carries the motion sensor (in the WMR family also the stored calibration and the tracking cameras: Microsoft's "HoloLens Sensors", `045e:0659`). USB. |
| `controlDevice` | device | yes | The model's companion (control) device. The model is recognised by it. USB. |
| `audioDevice` | device | no | The headset's audio device: only for the udev rules (its input devices may need hiding from the desktop) and the maintainer tools' sound. |
| `calibrationNames` | list of strings | no | Model names the stored calibration may carry. Informational: `hmd-tool info` notes a stored name outside the list; nothing matches on it. |
| `motionSensor` | object | yes | `{ "procedure": NAME }`: how the motion sensor is read. |
| `controlReports` | object | no | The control device's input reports (absent: none decoded). |
| `activation` | command list | no | Run once, before the first screen-on command. |
| `screenOn` | command list | no | Switches the panels on. |
| `screenOff` | command list | no | Switches the panels off. |

A DEVICE is an object:

| Field | Type | Required | Meaning |
|---|---|---|---|
| `bus` | string | yes | `"usb"` or `"bluetooth"` (the headset's devices are USB). |
| `vendorId` | hex string | yes | Vendor identifier. |
| `productId` | hex string | yes | Product identifier. |
| `description` | string | no | What the device is; written into the generated udev rules' comments. |
| `hideInputFromDesktop` | true/false | no | Default false (for controller models: true). The generated udev rules mark the device's input devices for libinput to ignore, so the desktop does not take its buttons (for example volume buttons) or its trackpad as its own. |

`motionSensor.procedure` vocabulary:

| Procedure | What it does |
|---|---|
| `wmr-hololens-sensors` | Output report `02 07` switches the stream on; input report 0x01 carries four samples of gyroscope (eight sub-samples each) and accelerometer with 100 ns timestamps; calibrated by the stored calibration's mixing matrices and biases and turned into the core axes (Monado's order). |

### `headset.controlReports`

A report is decoded for a field when its first byte is the field's report number and it is
at least the field's length long. Volume buttons are tried first, then the wear sensor and
the lens-separation dial (which may share a report), then the status report; anything else
is passed on as an unknown report.

| Field | Type | Required | Meaning |
|---|---|---|---|
| `volumeButtons` | object | no | `reportId`, `length` (2 to 64), `up` and `down`, each `{ "byte": N, "mask": M }` (`byte` 1 to 63 inside the report, `mask` 1 to 255; set means pressed). |
| `wearSensor` | object | no | `reportId`, `length`, `byte`: a byte that is non-zero while the headset is worn. |
| `lensSeparation` | object | no | The lens-separation dial (IPD): `reportId`, `length`, `byte` (its least significant byte), `bits` (1 to 16, little-endian, from bit 0 of `byte`); the raw-to-distance range `rawMin`, `rawMax` (raw values) and `minMicrometres`, `maxMicrometres` (the distances at them; all four or none; `rawMin` and `rawMax` must differ); `preferDescriptor` (true/false, default false). |
| `statusReportId` | whole number | no | A device status report, passed on undecoded, any length. |

The dial's range: when the control device's HID report descriptor declares the field (an
input field of `reportId` at bit offset `(byte - 1) * 8`, `bits` wide) with a usable logical
range and a positive physical range, the logical range is the raw range and the physical
range, read as micrometres, the distance. With `preferDescriptor` true that comes first and
the profile's range is the fallback; with false the profile's range comes first. Without
either, only the raw value is reported. Descriptors declare no unit for this range:
micrometres is an interpretation the model's notes justify.

### Command lists

A list of at most 32 steps, run in order. Every step is an object with an `op`; the
vocabulary is closed:

| `op` | Fields | What it does |
|---|---|---|
| `wait` | `ms` (0 to 10000) | Pauses. |
| `readFeature` | `device` (`"control"` or `"sensors"`), `reportId`, `length` (2 to 64, report number included), `onlyIfDeclared` (true/false, default false) | Reads a feature report; the answer (or the failure) is kept for diagnostics (`hmd-tool info` shows the activation's). With `onlyIfDeclared`, skipped when the device's report descriptor can be read and does not declare that feature report (asking for an undeclared report runs into a USB timeout of several seconds). A failed read does not stop the list. |
| `sendFeature` | `device`, `bytes`, `onlyIfDeclared` | Sends a feature report (report number first). A failure stops the list with the error. |
| `sendOutput` | `device`, `bytes` | Writes an output report. A failure stops the list with the error. |


## `display`

| Field | Type | Required | Meaning |
|---|---|---|---|
| `output` | object | no | How the headset's output is found: `{ "edid": { "manufacturer": "SEC", "productCode": "144a", "monitorName": "SEC144A" } }`. The output whose EDID (the RandR output property `EDID`) matches every field given is used; `manufacturer` (three upper-case letters) is required in `edid`, `productCode` (hex string) and `monitorName` (the monitor name descriptor's text, at most 13 characters) are optional. Without `edid`: the first output marked non-desktop (RandR `non-desktop` = 1). An output named on the command line (`--output NAME`) wins. |
| `nativeMode` | object | yes | The mode driven when the application asks for none: `width` (2 to 16384, the whole panel, even for a side-by-side layout), `height` (1 to 16384), `refreshRateHz` (optional; absent: the highest the output offers at that size). |
| `eyeLayout` | string | yes | Which part of the panel each eye sees: `"sideBySideLeftEyeLeft"` (one panel, left half for the left eye) is the only layout. |
| `scanout` | string | yes | How the panel turns a frame into light: `"global"` (all at once, or unknown) or `"rollingTopToBottom"` (rows light as they are scanned out; the row times come from the display mode). Used to time the last-moment reprojection per row. |
| `photonLatencyMs` | number | no | Extra delay from scan-out to light, milliseconds (0 to 100). Absent: the calibration's stated figure, else none. |

Where the lens optics come from: always the calibration (`calibration`).


## `calibration`

| Field | Type | Required | Meaning |
|---|---|---|---|
| `source` | string | yes | `"device"`: read from the device by `procedure`. `"inline"`: written in `headset`. |
| `procedure` | string | with `device` | The read-out procedure (vocabulary below). |
| `headset` | object | with `inline` | The whole calibration in the model-independent form (below). |

`calibration.procedure` vocabulary:

| Procedure | What it does |
|---|---|
| `wmr-stored-calibration` | The WMR configuration block of the sensor device: commands `02 0b`, `02 06` / `02 04`, `02 08` through output report 2, the 33-byte replies assembled into the metadata and data parts, the block's header (manufacturer, device, serial, name, revision), the JSON section de-obfuscated with the family's key, and its `CalibrationInformation` (displays with Polynomial3K distortion per colour, inertial sensors with temperature models, cameras with the Rational6KT lens model) converted into the model-independent form. |

### The inline calibration form

`codebrix_hmd_core::HeadsetCalibration` written as JSON
(`codebrix_hmd_profile::inline::headset_calibration_json` writes it). Conventions: poses are
relative to the headset's reference frame (for WMR headsets the first head-tracking
camera), axes +X right, +Y up, -Z forward, metres; a POSE is
`{ "orientation": [x, y, z, w], "position": [x, y, z] }` (a unit quaternion, within 0.001);
3 x 3 matrices are nine numbers, row by row. Every number reads back exactly as written to
`f32` (the distortion coefficients to the last digit of an `f64`).

| Field | Type | Required | Meaning |
|---|---|---|---|
| `identity` | object | no | `manufacturer`, `device`, `name`, `revision`, `revisionDate` (strings, each optional). No serial number or unique id: a profile describes a model. |
| `displays` | list | yes | Exactly one per eye: `eye` (`"left"` or `"right"`), `displaySize` ([width, height] in pixels, as the headset reports it; WMR headsets report the whole panel), `visibleCenter` ([x, y] pixels), `visibleRadius` (pixels), `affine` (nine numbers: normalised image-plane coordinates to undistorted panel pixels), `distortion` (three, red, green, blue: `{ "model": "polynomial3K", "center": [x, y], "k": [k1, k2, k3] }`), `pose`, `statedFov` (optional [horizontal, vertical]), `statedVblankToPhotonLatency` (optional number). |
| `inertialSensors` | list | yes | At least the accelerometer and the gyroscope: `kind` (`"accelerometer"`, `"gyroscope"`, `"magnetometer"`), `pose`, `mixMatrix` (nine numbers), `bias` ([x, y, z]; a raw reading `r` calibrates as `mixMatrix * r + bias`, in the sensor's own axes), `biasVariance` ([x, y, z]), `noiseStd` ([x, y, z]). |
| `cameras` | list | yes | `location` (for example `"HT0"`), `purpose` (`"headTracking"` or `"displayObserver"`), `sensorSize` ([width, height]), `pose`, `intrinsics`: `{ "model": "rational6KT", "principalPoint": [x, y], "focalLength": [x, y], "k": [k1 .. k6], "distortionCenter": [x, y], "p2", "p1", "metricRadius" }` (principal point and focal length as fractions of the image size). |

The family code calibrates the motion samples from the inline form exactly as from a stored
calibration (`WmrConfig::from_core`); `crates/codebrix-hmd-wmr/tests/inline_calibration.rs`
proves it with the development headset's and controllers' scrubbed calibrations.


## `cameras`

| Field | Type | Required | Meaning |
|---|---|---|---|
| `frameTransport` | string | yes | How the images arrive: `"uvc"` (the standard USB video interface, V4L2; implemented) or `"usbBulk"` (raw bulk transfers from the sensor device's vendor interface, as the reference driver reads every WMR model; named, NOT implemented: opening the cameras is refused). |
| `commandChannel` | object | yes | Where the exposure-and-gain command goes: the sensor device's `interface` (0 to 255) and bulk OUT `endpoint` (1 to 15). |
| `frameLayout` | string | yes | Procedure: `"wmr-side-by-side"`: the head-tracking cameras side by side in calibration order, below one metadata row (all head-tracking cameras of equal height). |
| `metadataRow` | object | yes | Byte offsets of the fields in each camera's part of the metadata row (16-bit fields big-endian): `size` (bytes that must be present, 1 to 4096), `exposure` (in sensor lines) and `sequence` (the frame counter, one byte) required; `gain` (one byte), `width`, `height`, `frameLines` (frame length in lines), `lineLength` (line length in pixel clocks) required with `"uvc"`. Every field must lie inside `size`. |
| `pixelClockHz` | whole number | with `"uvc"` | The sensor's pixel clock: turns line lengths into time. |
| `firstPayloadImageBytes` | whole number | with `"uvc"` | Image bytes in a frame's first USB payload: the frame's arrival is that many rows (in line times) after the end of the exposure, which places the exposure's middle in time. |
| `frameRates` | list of whole numbers | with `"uvc"` | The frame rates the model offers (1 to 1000; this library drives 30 and 90). |
| `controllerFrames` | object | no | The controller-tracking frames interleaved with the room frames: `frameRate` (one of `frameRates`), `cycle` (2 to 8 entries, `"room"` or `"controller"`, exactly one `"room"`: the repeating order; its phase against the frame counter is learnt at run time), `cameraIds` (object: camera location to the id that addresses that camera's controller frames in the exposure command; locations are two capital letters and a digit), `powerUp` (optional `{ "exposureUs", "gain" }`: their settings after power-up; the cameras are set to them at start, since the device keeps whatever an earlier session set). |

The exposure-and-gain command itself, the camera location numbers (`HT0` 0, `HT1` 1, `DO0`
2, `DO1` 3, `HT2` 4, `HT3` 5), the exposure limits (60 to 9000 us for room frames, 0 to
9000 for controller frames) and the gain limits (16 to 255; 16 is unity) are the family's
(the reference driver's protocol header) and stay in Rust.


## `controllers`

| Field | Type | Required | Meaning |
|---|---|---|---|
| `connection` | string | yes | `"bluetooth"` (each controller is a Bluetooth HID device of its own; implemented) or `"headsetTunnel"` (the controllers talk to the headset, which passes their reports on through its sensor device, as the reference driver drives some WMR models; named, NOT implemented). |
| `models` | list | with `bluetooth` | The accepted controller models, in order of preference: `name`, `bus` (`"bluetooth"`), `vendorId`, `productId`, optional `description`, optional `hideInputFromDesktop` (default true). Left and right are told apart by the device name (the reference driver's names "Motion controller - Left/Right", or a name containing left or right). |
| `reportLayout` | string | with `bluetooth` | The status report layout: `"wmr-og"` (the first-generation WMR controllers' report 0x01: button byte, 12-bit thumbstick, trigger, trackpad, battery, 24-bit accelerometer and gyroscope, 100 ns timestamp, LED sync status bytes). |
| `calibration` | object | yes | `{ "source": "device", "procedure": "wmr-controller-firmware" }` (the firmware block exchange: information block, calibration block de-obfuscated, serial block) or `{ "source": "inline", "left": ..., "right": ... }`, each in the inline controller form: `inertialSensors` (as for the headset, in the controller's own frame), `leds` (list of `{ "position": [x, y, z], "normal": [x, y, z] }`, metres, controller frame, core axes), optional `modelName`. |
| `ledModel` | string | no | Where the LED model comes from: `"calibration"` (each controller's own calibration; required for LED tracking and LED sync). |
| `ledSync` | object | no | `{ "procedure": "wmr-og-timesync" }`: the timesync and keepalive packets that pulse the LEDs in step with the controller frames (needs `cameras.controllerFrames` and `ledModel`). Absent: the LEDs are not synchronised. |
| `buttons` | object | no | The status report's button byte: one mask (1 to 255) per button of `menu`, `system`, `grip`, `thumbstickClick`, `trackpadClick`, `trackpadTouch`, `pairing`. Bits no button names are reported as unknown by the diagnostics. |
| `battery` | object | no | `{ "rawFull": N }`: `rawFull` (1 to 255) is the battery byte of a full battery; the percentage is `raw * 100 / rawFull`, rounded. Absent: no percentage. |
| `ledPulse` | object | no | The measured light of one LED pulse against where a controller frame's exposure lies, for simulations and offline comparisons (never live tracking): `trainType` (1 to 3), `exposureUs`, `points` (at least two `[offset in microseconds from the plateau's centre, level 0 to 1]`, offsets increasing; piecewise linear between them, 0 outside). |

The thumbstick and trigger scaling, the timestamp guard (the first report after the start
commands carries a stale timestamp: timestamps are accepted only once three continue one
another) and the LED sync packet layout are the `wmr-og` layout's and stay in Rust.


## `tracking`

| Field | Type | Required | Meaning |
|---|---|---|---|
| `cameraTimeOffsetMs` | number | no | Added to every camera frame's exposure middle on the motion sensor's clock, milliseconds (-50 to 50; default 0). The visual-inertial tracker refines it online. |
| `motionSensorNoise` | object | no | The motion sensor's noise as continuous-time densities: `gyroNoise` (rad/s/sqrt(Hz)), `accelNoise` (m/s^2/sqrt(Hz)), `gyroBiasWalk` (rad/s^2/sqrt(Hz)), `accelBiasWalk` (m/s^3/sqrt(Hz)). Absent: derived from the stored calibration (`ImuNoise::from_calibration`: its `Noise` figures as per-sample standard deviations at 1000 samples per second; its `BiasUncertainty` figures as bias variances, with a walk that moves the bias by 2 % of their square root in a minute). Measure and state the figures for a model that will ship. |
| `controllerTracking` | object | no | The controller tracking's defaults for this model, in the keys of the settings file's `controller_tracking` section (snake_case, one vocabulary for both: `ControllerPositionConfig::TUNING_KEYS`; for example `frames`, `exposure_us`, `gain`, `time_offset_ms`, `led_sync`, `led_intensity`, `led_offset_us`, `led_offset_left_us`, `led_offset_right_us`, `led_train_type`). Values are numbers, strings or true/false. Applied over the family code's neutral defaults (`ControllerPositionConfig::for_profile`) before the user's settings; the family code checks each key and value when it applies them (a wrong value is refused with the profile's path, an unknown key is a warning). |


## How the other "headsets" use the same mechanism

- A RECORDING carries the profile it was made with: `profile.json` in its folder, the text
  exactly as given (the header's `source.profile` names it). It is played back as that
  headset, always. A recording made before recordings carried their profile is opened only
  with a profile supplied for it (the tools: `--profile FILE`, `CODEBRIX_HMD_PROFILE`, or the
  user's `~/.config/hmd/headset.profile.json`); without one it is refused with how to give one.
- The SYNTHETIC headset of the tests is a model with a profile of its own
  (`codebrix_hmd_record::synthetic::profile`, built in code and validated by the same loader),
  which its sources carry and its recordings store.


## udev rules

`codebrix_hmd_profile::udev_rules` (and `hmd-tool udev-rules [--out FILE]`) writes the rules
a profile's devices need: hidraw access to the control device and to the sensor device; raw
USB access to the sensor device when the profile has cameras (their commands go there);
hidraw access to each Bluetooth controller model (by HID bus, vendor and product); then
libinput told to ignore the input devices of the controllers and of every headset device
marked `hideInputFromDesktop`. Controller models are sorted by identifier. The SamsungOdyssey
package's `udev/70-odyssey-hmd.rules` and `setup/70-odyssey-hmd.rules` are exactly the
generator's output for its profile (a test fails when they drift: generate them again after
changing the profile).
