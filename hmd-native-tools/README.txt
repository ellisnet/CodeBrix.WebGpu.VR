================================================================================
hmd-native-tools - the Rust side of CodeBrix.WebGpu.VR
================================================================================

WHAT IS HERE
--------------------------------------------------------------------------------
A Cargo workspace for Linux x86-64 (the only platform it is built for) that
drives a PC virtual reality headset and its motion controllers directly (no
separate VR runtime or compositor in between):
direct display through an X11 output lease and a wgpu surface, lens correction,
head tracking (rotation and position) from the headset's own motion sensor and
cameras, controller tracking from the controllers' LEDs, and a runtime for VR
applications. The code implements PROTOCOL FAMILIES (Windows Mixed Reality);
a headset MODEL is a JSON headset profile (HEADSET PROFILES). The first and
only supported model is the Samsung HMD Odyssey (2017) with its two
Bluetooth motion controllers.

  Cargo.toml, Cargo.lock    the workspace; the lock pins every crate (version and
                            checksum); builds always pass --locked
  .cargo/config.toml        replaces crates.io with vendor/ and turns the network
                            off for cargo
  crates/                   the library crates (below)
  tools/                    the maintainer tools (below); never shipped
  vendor/                   every third-party crate the build needs (VENDORED CRATES)
  licenses/                 crates.tsv (the licence check of every vendored crate),
                            compose-license-codebrixhmd.sh, texts/ and the composed
                            LICENSE-CodeBrixHmd.txt (THE LICENCE TEXT OF THE LIBRARY)
  linux/                    the manylinux container build of the shipped library
                            (THE SHIPPED LIBRARY)
  specs/expected-exports.txt  the exact symbols the shipped library exports
  specs/headset-profile-schema.md  the headset profile schema, field by field
                            (HEADSET PROFILES)
  unstripped/linux-x64/     the shipped library before strip, for crash triage (never
                            shipped; git-ignored: kept on the build machine)
  BUILD-PROVENANCE.txt      how the adopted library was built
  revendor.sh               regenerates vendor/ from Cargo.lock
  setup/                    udev rules and their install script (UDEV RULES)
  THIRD-PARTY-NOTICES.txt   ported code, published methods and every crate in the lock
  UPSTREAM.txt              where the ported code and the vendored crates come from
  target/, build-scratch/,  build output, the container build's staging copy and its
  output/                   results (git-ignored)

THE LIBRARY CRATES
--------------------------------------------------------------------------------
  codebrix-hmd                the native library an application loads
                              (libcodebrix_hmd.so): ONLY the C interface
                              (include/codebrix_hmd.h, ABI 1.8) over the session layer.
                              Built for shipping ONLY by linux/build.sh (THE SHIPPED
                              LIBRARY)
  codebrix-hmd-session        the session layer behind the C interface: handles,
                              the command queue with atomic batches, the published
                              frames, the event queue and statistics; LIVE sessions
                              (the runtime's frame loop on a render thread) and
                              HEADLESS ones (no device, scripted frames, with or
                              without a GPU); the runtime application that applies
                              the commands, runs native locomotion, owns the 3D
                              scene (codebrix-hmd-graphics), native text
                              (codebrix-hmd-gpu) and 2D drawings on panels
                              (codebrix-hmd-animation) on the runtime's device and
                              draws them with the application's panels (THE SESSION
                              LAYER, THE SESSION'S SCENE, 2D DRAWINGS IN A SESSION)
  codebrix-hmd-core           headset-model-independent types: device trait,
                              calibration data, orientation tracking, the captures
                              folder (RUN-TIME OUTPUT FOLDER)
  codebrix-hmd-profile        headset profiles: the one reader and validator, the
                              inline calibration form, the udev rules generated
                              from a profile, how the tools find a profile
                              (HEADSET PROFILES)
  codebrix-hmd-hidraw         direct access to Linux hidraw devices (no C library)
  codebrix-hmd-v4l2           direct access to Linux V4L2 video capture devices (no C
                              library); thread scheduling helpers
  codebrix-hmd-wmr            driver for the Windows Mixed Reality protocol family:
                              headsets and their motion controllers, driven as
                              their profile says; names no model
  codebrix-hmd-display        owns a headset's panel: RandR output lease, wgpu DRM
                              surface, lens correction, stereo frame loop (the output's
                              mode is set by a black frame while it opens: 1.3 s on the
                              development laptop's HDMI, so frames flow from the first)
  codebrix-hmd-vision         image processing for inside-out tracking: pyramids,
                              corners, Lucas-Kanade point tracking
  codebrix-hmd-record         recording and replay of the tracking cameras and the
                              motion sensor; camera-to-motion-sensor time alignment
  codebrix-hmd-vio            visual-inertial odometry: six-degrees-of-freedom head
                              tracking from the cameras and the motion sensor
  codebrix-hmd-constellation  optical tracking of the motion controllers by their LED
                              constellations, fused with their motion sensors
  codebrix-hmd-tracking       live head and controller tracking: one owner of the
                              headset's sensors, LED sync, pose fusion for rendering
  codebrix-hmd-runtime        reusable VR application runtime: display and tracking,
                              controllers, play space (with an altitude) and locomotion
                              with a walk area,
                              settings, watchdog, session recording, an offscreen mode
                              for scripted tests, panels (incl. following the gaze),
                              and its own interface that every application gets: the
                              controllers' ACTIVATION FLOW and the hold-MENU MENU
                              (THE RUNTIME'S INTERFACE)

  codebrix-hmd-gpu            the GPU base of the renderers: the device the runtime
                              opened (and a headless one for tests), error forwarding,
                              drawing clocks with named time points, the maths types,
                              and native text: fonts from bytes, shaping, measuring,
                              paragraphs, glyph rasterising, a glyph atlas and its
                              upload, pictures of text
  codebrix-hmd-graphics       the retained 3D scene drawn for two eyes: meshes and lit
                              materials, models read from CBMD model-data blobs (PBR,
                              skinning, node animation, levels of detail, paced loading
                              on a loading thread), the animation player, lighting, sky,
                              fog, fade, ground, quality settings, hidden-area masks;
                              local lights, shadows, environments, HDR and bloom; glow
                              layers, GPU particle systems, animated textures, sprite
                              canvases; water (wave fields, open-water waves, water
                              surfaces with per-eye scene captures); single-pass stereo
                              (multiview) with a measured Auto policy

  codebrix-hmd-animation      real-time 2D drawing and animation for panels (the
                              drawing session of CodeBrix.WebGpu.VR.Animation): layers,
                              shapes, fills, strokes, paths, text and text blocks,
                              keyframe tracks and bindings, camera, timelines, playback,
                              pictures, sprites, effects, masks, frame operations,
                              transitions, noise, particles, captions, formations,
                              trains, staggers, SVG (usvg) and Lottie (velato) documents,
                              brush strokes and painting plans, ownership maps, 2D water,
                              safe areas, the debug overlay; drawn by its own GPU renderer
                              (stencil-then-cover, 4x MSAA) into a texture of a chosen
                              size, once per frame and only when the drawing or its time
                              changed. Its vr module is what the session uses: a
                              drawing DESCRIBED as plain data, the retained Drawing made
                              from it (native clock, cue events, exports), fonts as bytes
                              and the synchronous measuring services (2D DRAWINGS).
                              Linked into the shipped library through the session
                              (2D DRAWINGS IN A SESSION)

  codebrix-hmd-audio          positional headphone audio (PulseAudio protocol, binaural
                              spatialisation, generated sounds). TOOL-ONLY: it is
                              here because codebrix-hmd-tool plays cue sounds with it
                              during guided hardware sessions. No library crate
                              depends on it and it is never part of the shipped
                              library; keep it that way (application sound belongs to
                              the managed side).

THE TOOLS (tools/; maintainer programs, not shipped)
--------------------------------------------------------------------------------
Each crate is named codebrix-hmd-*, its command keeps the short name:

  codebrix-hmd-tool          hmd-tool: probes and exercises the headset and the
                             controllers (identity and calibration, motion sensor,
                             cameras, recordings, replay, offline tracking evaluation,
                             guided LED sessions with cue sounds). `hmd-tool help`.
  codebrix-hmd-demo          hmd-demo: a head-tracked, lens-corrected stereo demo scene
                             on the headset, with controllers; also self-tests with and
                             without the headset. `hmd-demo --help`.
  codebrix-hmd-display-test  hmd-display-test: leases the headset's panel and presents a
                             timed stereo test pattern.

The binaries are target/release/hmd-tool, hmd-demo and hmd-display-test.

READING GUIDE: HOW THIS CODE DRIVES A HEADSET AND ITS CONTROLLERS
--------------------------------------------------------------------------------
For someone with a headset of the Windows Mixed Reality family on the desk who wants to
learn how it is driven on Linux (or adapt this code to a sibling model). Each crate's
lib.rs opens with a map of its modules in reading order; the order below is the path from
the device to the picture.

  0. WHAT THE DEVICE IS. specs/headset-profile-schema.md, then the Samsung HMD Odyssey's
     profile (../src/CodeBrix.WebGpu.VR.SamsungOdyssey/Profiles/
     samsung-hmd-odyssey.profile.json): its USB and Bluetooth identities, report layouts,
     commands, display mode, cameras and controllers, every fact with how it is known in
     the profile's "notes". What is specific to one model is there; the code is the
     protocol family.
  1. TALKING TO IT. codebrix-hmd-hidraw (Linux hidraw, no C library), then
     codebrix-hmd-wmr: protocol.rs (the motion sensor's reports and their scaling),
     readout.rs, config_key.rs and config.rs (reading and decoding the calibration the
     headset stores), device.rs and control.rs (the sensor and control devices, the screen
     commands, the lens-separation dial), controller/ (the Bluetooth controllers: reports,
     the firmware exchange that reads their calibration, LED synchronisation in led.rs,
     handing the LED rings back at the end in release.rs).
  2. CAMERAS. codebrix-hmd-wmr camera.rs (how the tracking cameras are started, the frame
     layout of the images side by side, the metadata row, room frames and the darker
     controller frames, exposure in camera/auto_exposure.rs) with codebrix-hmd-v4l2 (the
     video capture device, no C library). codebrix-hmd-record records and replays cameras
     and motion sensor together and aligns the camera clock to the sensor clock
     (time_offset.rs).
  3. DISPLAY. codebrix-hmd-display: lease.rs and output.rs (an X11 RandR output lease of
     the headset's panel), surface.rs (a wgpu surface on it), distortion.rs and, in
     codebrix-hmd-core, optics.rs and camera_model.rs (lens correction and camera models
     from the stored calibration), pacing.rs and timing.rs (frame pacing).
  4. HEAD TRACKING. codebrix-hmd-core orientation.rs (rotation from the motion sensor),
     codebrix-hmd-vision (corners, Lucas-Kanade tracking) and codebrix-hmd-vio
     (visual-inertial odometry: position from the cameras and the motion sensor).
  5. CONTROLLER TRACKING. codebrix-hmd-constellation: model.rs (the LED positions and
     which LEDs a ring hides), blobs.rs and blob_track.rs (bright spots in the controller
     frames), p3p.rs and search.rs (matching spots to LEDs), tracker.rs and fusion.rs (pose
     from LEDs fused with the controller's own motion sensor).
  6. LED SYNCHRONISATION. codebrix-hmd-tracking led_sync.rs (keeping each controller's
     LED flashes inside the cameras' controller-frame exposures), with led_session.rs and
     sync_timeline.rs; the record of what was tried and failed is in those files.
  7. ALIGNMENT AND LIVE TRACKING. codebrix-hmd-tracking controllers.rs and
     controller_position.rs (one owner of all the sensors; a controller aligned by a MENU
     tap where its picture is shown, the cameras judging the tap), then
     codebrix-hmd-runtime live.rs (the headset loop: display, tracking and rendering
     together) and activation/ (what the wearer sees while aligning).

With a device on the desk, run the tools in this order (each opens only what it needs; the
udev rules must be installed first, see UDEV RULES; give the profile with --profile FILE):
  hmd-tool profile, then hmd-tool info (the headset is found and its calibration read),
  hmd-tool imu (the motion sensor streams), hmd-tool camera (PNG files of both camera
  kinds into captures/), hmd-tool controllers (the paired controllers, their calibration
  and inputs), hmd-display-test (the panel is leased and shows a test pattern), and last
  hmd-demo (everything together on the headset). hmd-tool help lists the rest
  (recordings, replay, offline tracking evaluation, the guided LED checks).

BUILDING AND TESTING OFFLINE
--------------------------------------------------------------------------------
Only RELEASE builds are used (also for tests and documentation). From this folder:

  cargo build --release --workspace --offline --locked
  cargo test  --release --workspace --offline --locked
  cargo doc   --release --no-deps --workspace --offline --locked

All three must finish with no warning. Cargo takes every crate from vendor/ and never
contacts the network (.cargo/config.toml also sets net.offline). To prove that nothing
comes from the user's own cargo folder, run them with an empty CARGO_HOME:

  mkdir /tmp/empty-cargo-home
  CARGO_HOME=/tmp/empty-cargo-home cargo build --release --workspace --offline --locked

(The toolchain itself still comes from the installed rustup/rustc.)

The GPU proofs of codebrix-hmd-graphics (tests/*_proof.rs) render scenes offscreen on the
machine's Vulkan adapter for both eyes of the Samsung HMD Odyssey (its profile and the
development headset's stored calibration fixture), write the images side by side as PNG
files to $CODEBRIX_HMD_CAPTURES/graphics-proofs/ (else codebrix-hmd-graphics-proofs/ in the
system's temporary folder), and append the GPU time of both eye passes to costs.tsv there.
Without a GPU they print SKIPPED and pass. The proof with the forest game's real models
needs CBMD blobs made from the game's assets outside this tree (glTF is parsed only on the
managed side): point CODEBRIX_HMD_MODEL_BLOBS at their folder; without it that proof says
SKIPPED (the multiview proof's temple part also reads temple-T05.cbmd from that folder).
Run the GPU proofs with --test-threads 1 when their timings matter. Two-pass frames render
each eye into its own texture (the method of every cost recorded); set
CODEBRIX_HMD_PROOF_EYE_LAYERS=1 to render them into the layers of one 2-layer texture as the
headset display's eye texture is made (one-pass multiview frames always do).

Tests that need hardware are #[ignore]d (they play sound through the headset, or need a
recording that is not part of the tree); the GPU tests of codebrix-hmd-display render
offscreen on any Vulkan adapter (no display is used) and pass without one. The tests
that write files write into the system's temporary folder or Cargo's per-target
temporary folder, never into the tree. The scheduling tests of codebrix-hmd-v4l2 judge
the nice value relative to the one the tests were started with, so the tests may also
run under `nice`.

TOOLCHAIN
--------------------------------------------------------------------------------
The code is edition 2024 and is built with Rust 1.100 (the workspace's rust-version;
cargo refuses an older toolchain). There is deliberately no rust-toolchain.toml: with
rustup, such a file makes the first cargo command download the named toolchain when the
installed one carries another name (for example "stable"), which breaks offline
building. The container build pins the toolchain in its image instead.

wgpu
--------------------------------------------------------------------------------
wgpu and its engine crates (wgpu-core, wgpu-hal, wgpu-types, naga, ...) are pinned to
exactly 29.0.3, the engine under the wgpu-native used by CodeBrix.WebGpu. Never move
them. Every capability of wgpu 29.0.3 may be used (including drawing both eyes in one
pass); a feature that version cannot provide is left out.

VENDORED CRATES
--------------------------------------------------------------------------------
The repository never fetches crates: vendor/ holds every crate Cargo.lock names, in
`cargo vendor --versioned-dirs` form (one NAME-VERSION folder per crate, with its
.cargo-checksum.json), and .cargo/config.toml makes cargo use that folder as crates.io.

What cargo requires: it resolves Cargo.lock for EVERY platform, so every package in the
lock must exist in the directory source, including crates that only Windows, macOS or
WebAssembly builds compile (windows-sys, objc2, js-sys, ...) and crates behind features
that are not enabled; with any one of them missing, cargo stops with "no matching
package named ... found". The lock cannot be trimmed instead: those crates are named by
platform-specific dependencies of unmodified crates (wgpu-hal, nusb, rustix, ...).

So vendor/ holds two kinds of folders:
  * the crates a Linux x86-64 build compiles (normal, build and dev dependencies of the
    whole workspace): each one exactly as published, byte for byte, licence files
    included;
  * every other crate of the lock as a PLACEHOLDER: its published Cargo.toml unchanged
    (so cargo resolves the real dependency graph and the lock stays exactly as it is),
    an empty library source file, a PLACEHOLDER-README.txt saying what it is, and a
    .cargo-checksum.json whose "package" is the real crate's checksum (the one in
    Cargo.lock) and whose "files" lists exactly the placeholder's files. A placeholder
    is never compiled on Linux x86-64. Before building for another platform, the real
    crates must be vendored in their place (run revendor.sh with that platform's target
    in its `cargo tree --target` line, or keep every crate real).
This keeps vendor/ at about 100 MB instead of about 260 MB (the Windows bindings alone
are about 130 MB). licenses/crates.tsv says which folder is which.

The vendor/.gitignore re-includes everything below vendor/: the repository's root
.gitignore holds .NET patterns (x86/, [Aa][Rr][Mm]/, [Dd]ebug/, ...) that also match
source folders of some crates, and cargo rejects a crate with a missing file.

When a crate is bumped (never wgpu's 29.0.3 family):
  1. Change the requirement in Cargo.toml if needed.
  2. Update Cargo.lock in a copy of the workspace OUTSIDE this tree (cargo reads
     .cargo/config.toml from every parent folder, and this one forbids the network):
       d=$(mktemp -d)
       cp -r Cargo.toml Cargo.lock crates tools "$d"/
       (cd "$d" && cargo update -p NAME --precise VERSION)
       cp "$d"/Cargo.lock .
     Check the lock's diff: only the intended crates may change.
  3. ./revendor.sh   (network; or ./revendor.sh --offline when the user's cargo cache
     already holds every crate; or ./revendor.sh --from DIR [--from DIR ...] to take
     every crate from folders of vendored crates - the current vendor/ and each DIR,
     another workspace's `cargo vendor --versioned-dirs` folder - with no network and
     no cargo cache: the crates are copied from those folders byte for byte). It
     rebuilds vendor/ (real crates and placeholders), keeps the old folder as
     vendor.old/ and lists the crates added and removed. A crate that is not in the
     cargo cache needs the network or --from with a folder that holds it.
     To add a crate offline, Cargo.lock is updated in the copy of step 2 with the same
     kind of source: a .cargo/config.toml there replacing crates.io with a directory of
     links to the crate folders (vendor/ and the other folders), then any cargo command
     that resolves (cargo metadata) adds exactly the new entries.
  4. Prove it: the three commands of BUILDING AND TESTING OFFLINE with an empty
     CARGO_HOME, zero warnings, all tests passing.
  5. For every crate added: check its licence (licenses/crates.tsv: accepted without
     question are Apache-2.0, MIT, BSD-2-Clause, BSD-3-Clause, 0BSD and choices that
     include one of them; Zlib, ISC, Unicode-3.0 and CC0-1.0 are accepted as the
     decisions recorded in crates.tsv's verdicts show - the composition script clears
     exactly these nine for the shipped library; copyleft (GPL, LGPL, MPL, EPL, ...)
     is never allowed, not even as a build or test dependency), and update
     licenses/crates.tsv and THIRD-PARTY-NOTICES.txt section 6 (add and remove); then
     licenses/compose-license-codebrixhmd.sh --update-tsv (the library's graph column and
     its licence text) and a new build of the shipped library (THE SHIPPED LIBRARY).
  6. Remove vendor.old/ and the scratch folders.

HEADSET PROFILES
--------------------------------------------------------------------------------
Everything specific to one headset model and its controllers is data: its headset
profile, a JSON document (schema: specs/headset-profile-schema.md). The Rust code
implements protocol families and never names a model; WmrHeadset, the cameras, the
controllers, the display options and the tracking defaults all come from the profile,
and nothing opens a headset without one. Facts are fields; multi-step protocol code
stays in Rust under a procedure NAME the profile selects; short command sequences are
lists from a closed vocabulary; the provenance of every fact is in the profile's
"notes".

  The Samsung HMD Odyssey's profile has ONE home:
    ../src/CodeBrix.WebGpu.VR.SamsungOdyssey/Profiles/samsung-hmd-odyssey.profile.json
  (the SamsungOdyssey package ships it). The Rust tests read that very file
  (codebrix_hmd_profile::testing, a feature only test builds enable); nothing compiled
  into a shipped binary holds it or its path.

How the tools get a profile: --profile FILE (hmd-tool takes it anywhere on the line),
else the file the environment variable CODEBRIX_HMD_PROFILE names, else the user's
~/.config/hmd/headset.profile.json ($XDG_CONFIG_HOME/hmd/ when that is set). A command
that opens the headset or the controllers refuses to run without one and says how to
supply it:

  target/release/hmd-tool --profile ../src/CodeBrix.WebGpu.VR.SamsungOdyssey/Profiles/samsung-hmd-odyssey.profile.json info
  target/release/hmd-tool --profile FILE profile     read and check a profile; lists what
                                                     this build cannot drive
  target/release/hmd-tool --profile FILE udev-rules [--out FILE]

A RECORDING carries the profile it was made with (profile.json in its folder) and is
always played back as that headset; a recording made before recordings carried their
profile needs one supplied as above. The SYNTHETIC headset of the tests has a profile
of its own (codebrix_hmd_record::synthetic::profile).

crates/codebrix-hmd-profile/tests/fixtures/ also holds an UNTESTED PAPER PROFILE of the
Samsung HMD Odyssey+, written only from the permissively licensed reference code: a
loader test fixture that shows which fields a second model needs; not a claim of
support, never shipped.


RUN-TIME OUTPUT FOLDER
--------------------------------------------------------------------------------
Everything the tools and the runtime write at run time (recordings, controller report
logs, saved calibrations, session logs, review images, camera samples) goes to the
captures folder, which is decided when the program RUNS, never when it is compiled:

  1. $CODEBRIX_HMD_CAPTURES, if set and not empty;
  2. else $XDG_DATA_HOME/codebrix-hmd/captures (XDG_DATA_HOME must be absolute);
  3. else $HOME/.local/share/codebrix-hmd/captures;
  4. else codebrix-hmd/captures in the system's temporary folder.

It is created on first use. codebrix_hmd_core::captures_dir() is the one function for
it; the usage texts call it captures/. Command-line options that name a file or folder
explicitly (--selftest-offscreen DIR, --offscreen DIR, ...) still decide where that goes. The marker file OWNER_TESTING in the captures folder
(while a live test runs on the headset) makes the tools' offscreen GPU work wait; the
library's headless sessions ignore it (OffscreenOptions::wait_for_live_tests).

The offscreen modes (codebrix-hmd-runtime's offscreen mode, hmd-demo
--selftest-offscreen) take the lens optics from the profile's inline calibration, or,
for a model that supplies its calibration itself, from a stored calibration of one such
headset in the captures folder, PROFILE-ID-calibration.json (for the Samsung HMD Odyssey
samsung-hmd-odyssey-calibration.json). Copy the development headset's calibration from
crates/codebrix-hmd-wmr/tests/fixtures/odyssey-headset-calibration.json there under that
name, or save your own headset's with `hmd-tool info` (written as SERIAL-config.json)
and copy it.

Settings stay where they were: ~/.config/hmd/settings.json (or $XDG_CONFIG_HOME/hmd/).

TEST FIXTURES
--------------------------------------------------------------------------------
crates/codebrix-hmd-wmr/tests/fixtures/ holds the real stored calibrations of one
Samsung HMD Odyssey and its two controllers, with the serial numbers replaced by a
placeholder (its README.txt has the details).

UDEV RULES
--------------------------------------------------------------------------------
Without the rules in setup/70-odyssey-hmd.rules no program can open the headset, its
cameras or the controllers as a normal user. setup/install-udev-rules.sh installs them
(it asks for sudo); its header explains every rule and the controllers' pairing.

The rules are GENERATED from the profile's device identifiers
(codebrix_hmd_profile::udev_rules), never edited by hand:

  target/release/hmd-tool --profile ../src/CodeBrix.WebGpu.VR.SamsungOdyssey/Profiles/samsung-hmd-odyssey.profile.json \
      udev-rules --out setup/70-odyssey-hmd.rules
  cp setup/70-odyssey-hmd.rules ../src/CodeBrix.WebGpu.VR.SamsungOdyssey/udev/

The SamsungOdyssey package ships the second copy. A test of codebrix-hmd-profile fails
when either differs from the generator's output.

THE CONTROLLERS' LED RINGS AT THE END
--------------------------------------------------------------------------------
While a session runs, the library drives each controller's LED ring (the LED sync). A
controller keeps the last sync it was given after the program has gone, so without help
its ring would stay lit brightly until it is switched off. So whenever the library stops
using a controller (the session closed or dropped, a tool ending, the controller dropped
after losing data), its driver hands the ring back (codebrix_hmd_wmr::controller::release):
by default a last sync at the lowest intensity, then the controller's start-up commands
without the clock reset (re-initialise, quiesce/restart, reports and motion sensor on).
Seen on the Samsung HMD Odyssey's controllers: both rings go back to their own idle state
(dim only while moved, off when still). Both controllers at once, at most 0.4 s, one line
each saying what was sent and answered ("left controller: LEDs released (...)" or "... not
acknowledged"); in a C# session the lines are also handed to the runtime's log sink, so they
arrive as Log events while the session ends: cbhmd_session_end (#8a) ends a session WITHOUT
freeing it, the C# VrSession.Close() reads those events into ClosingEvents before it frees
the session, and the forest game writes them at the end of its session log. The
tools (hmd-tool, hmd-demo) do the same on Ctrl+C, SIGTERM and SIGHUP (the terminal window
closed), and the runtime's watchdog before it ends a hung process. A library inside another application
never takes over that application's signals: there it happens when the session is closed
(the C# VrSession closes on Dispose and from its finaliser). Nothing can run on a hard
kill (SIGKILL) or a crash; switching a controller off and on always restores it.

`hmd-tool led-release [--variant reinit|reset-sync|dim|off-packet|none]` lights the rings,
releases them and waits, to check a sequence by eye (for another controller model, say);
any program takes the variant from CODEBRIX_HMD_LED_RELEASE without a rebuild. The status
reports' sync bytes are no test of the ring's state: the rings must be looked at.

THE RUNTIME'S INTERFACE
--------------------------------------------------------------------------------
codebrix-hmd-runtime runs and draws its own interface for every application, on the
headset and offscreen (crates/codebrix-hmd-runtime/src/activation/ and src/menu.rs):

  * the controllers drawn as boxes in their plate colours (left orange, right blue) with
    their L and R letters;
  * the ACTIVATION FLOW of the menu button alignment rule: a parked controller striped
    where it waits, its menu button pulsing magenta under a bouncing yellow arrow (green
    and still when a tap would count, flashing red after a refused tap), its camera ghost
    see-through where the cameras see it, the large central plate (activation
    instruction, connection-lost messages through a scheduler that keeps every message up
    long enough to read, a refused tap's hint, flashing, for 3 s), HOLD TO STRAIGHTEN's
    green plate flash, REALIGN (the runtime waits until every connected controller is
    aligned again);
  * the hold-MENU MENU: a held menu button fills a ring and opens the menu 2 m ahead; the
    stick or a controller's ray moves the highlight, the trigger chooses; the built-ins
    RESUME, REALIGN and RECENTRE act in the runtime, the application supplies its own
    entries and is told which was chosen (RuntimeEvent::MenuChosen);
  * the comfort vignette at the strength the application asks for;
  * the LOADING DISPLAY (src/activation/loading.rs) while the application asks for it
    (Control::loading): a field of one colour over everything and one line, world-locked and
    following the gaze lazily; meanwhile the activation flow waits, taps are captured, the
    menu cannot open, and the dynamic render scale is held while only the field is drawn;
  * all of this text in the built-in dot font, or in the application's font
    (Control::lettering, src/lettering.rs: the Lettering trait; the session supplies one made
    from a font): the plate keeps its letter size (shrunk to at most 3/4 where the font's text
    is wider than the dot font's), the menu's pictures are filled by measuring.

The application chooses what is shown (Control::activation, Control::menu) and hears
about everything through RuntimeEvents. It is drawn in a pass of its own over the
application's picture.

Review images of it, drawn by a headless session on the GPU exactly as a wearer sees them
(both eyes side by side; the stored calibration of a Samsung HMD Odyssey must be in the
captures folder, see RUN-TIME OUTPUT FOLDER):

  cargo run --release --offline -p codebrix-hmd-session --example activation_review -- \
      --profile ../src/CodeBrix.WebGpu.VR.SamsungOdyssey/Profiles/samsung-hmd-odyssey.profile.json

They go to captures/activation-review-session/: the five states of the forest game's
activation script, the hold ring, the menu open, an entry pointed at, REALIGN under way.

2D DRAWINGS (codebrix-hmd-animation)
--------------------------------------------------------------------------------
Made from the 2D animation crate of CodeBrix.WebPlatform.WebGpu (every module came
across; the browser's canvas-layer host, its testing readback, its CPU clock reading and
its PNG/JPEG decoders did not: the crate's documentation says what differs and why).

  Drawing path   rendering::OffscreenRenderer renders a recorded frame into a texture
                 view the caller owns (Rgba8UnormSrgb for a panel): linear light,
                 premultiplied alpha, the view LOADED (the caller, or vr::Drawing, clears
                 it first). Units are the drawing's calibrated units, y down.
  VR side        vr::DrawingDescription (plain data, Send + Sync; the managed side's
                 CBDS blob is read into it, specs/cbds-format.md) -> vr::Drawing (retained; replaced
                 whole on a commit; clock fixed or a playback controller advanced by the
                 scene step; render() records NOTHING when the description, the time and
                 the size are unchanged; cue events; element bounds; safe-area checks;
                 mask, ownership-map and pixel exports). vr::FontSet holds fonts as bytes;
                 vr::services measures and lays out text with the engine that draws.
  Tests          the unit tests ported with the code (text values need Roboto and Open
                 Sans: set CODEBRIX_HMD_ANIMATION_TEST_FONTS to a folder holding
                 Roboto/Roboto-Regular.ttf, Roboto/Roboto.ttf and
                 OpenSans/OpenSans-Regular.ttf - the repository's ../tests/assets/fonts/
                 holds exactly these; without it those tests print SKIPPED and pass); GPU proofs:
                 tests/demo_scenes.rs (the browser sample's 72 demo scenes, three times
                 each, with their own sample-point checks) and tests/drawing_proofs.rs
                 (descriptions -> drawings; the redraw costs with
                 CODEBRIX_HMD_DEMO_COSTS=1). Images go to $CODEBRIX_HMD_CAPTURES/
                 animation-proofs/ (else the temporary folder). tests/demo/ and
                 tests/fixtures/ are the sample's own scene code and documents (SVG,
                 Lottie, captions), written for it.

2D DRAWINGS IN A SESSION (codebrix-hmd-session: drawings.rs, drawing_services.rs)
--------------------------------------------------------------------------------
  Objects        a drawing is a session handle (kind 17); drawing FONTS (kind 18) and the
                 RESOURCES descriptions name by the managed side's id (pictures, SVG and
                 Lottie documents, stroke records, brush tips) are process-wide: uploaded
                 once, parsed on the calling thread, shared by every session. A LIVE
                 picture belongs to one session (made and written on its render thread:
                 the 2D crate's live pictures are thread-bound).
  Commit         cbhmd_drawing_scene_set reads the CBDS blob on the CALLING thread
                 (resources resolved by handle, the FONT records checked against the
                 drawing fonts given) and queues it; the render thread makes it into the
                 vr::Drawing (replace keeps the clock; a failure keeps the old one and
                 sends ResourceFailed). A blob that names live pictures is read again there.
  Clock          fixed (the blob's time, or cbhmd_drawing_clock_set) or a playback
                 controller (play, pause, seek, speed, loop, largest step) advanced by the
                 frame's dt in the update; cues entered / left and the end of a playback
                 become DrawingCue events (i0 0 / 1 / 2, text the cue); clocks are
                 published for cbhmd_drawing_clock_read.
  Panels         cbhmd_panel_drawing_attach: a texture of the chosen size (1..4096 a side)
                 shown premultiplied in both eyes, one pass or two; a look per panel
                 (SessionRenderOptions) and a wipe between two drawings (SessionWipe). A
                 shown panel is drawn into ONLY when its drawing's revision, time, look,
                 wipe, size or (with live pictures) a live write changed; the frame's
                 redraws go in one command buffer submitted before the eyes, timed by a
                 pair of timestamps (statistics: drawings, attached, redraws this frame
                 and in all, CPU and GPU ms, texture bytes).
  Threads        the 2D renderer and the drawings are not Send: they live in a thread-bound
                 part (a live session's render thread never changes; a headless session
                 stepped from a new thread makes them again from the descriptions, leaking
                 the old part rather than dropping it on the wrong thread).
  Services       on the calling thread, never through a frame: text (#110), geometry
                 (#111), SVG facts (#113a), SVG part bounds (#113b), Lottie
                 warnings (#115a), picture edges (#120a),
                 renders to pixels or masks (#109; WAITS for the GPU: the session's, or
                 the library's own device made at the first render without a session) and
                 ownership maps (#121). Layouts: specs/drawing-services-format.md.
  Stereo         (ABI 1.5-1.6) a panel may show each eye its own picture: AttachSpec::stereo
                 makes the panel's texture two layers (0 left, 1 right), bound by the
                 runtime's panel renderer per eye (a pass per eye: the eye's layer through
                 the mono pipelines; one multiview pass: a pipeline set of its own, made at
                 the first stereo panel shown, samples the view's layer - a mono panel pays
                 nothing). A PAIR draws each eye's drawing (and wipe) into its layer only
                 when IT changed; with clocks together the right eye's drawings take the
                 left's clocks every frame after they advance. A SHIFT draws one drawing
                 (and its wipe's second) once per eye with SessionRenderOptions::eye_shift
                 = -/+ separation / 2: a layer of parallax p lies p * separation units
                 further right in the right eye (behind the surface when positive);
                 separation 0 is a mono attachment; the default is 2 % of the calibrated
                 width; effective_separation() scales it down so that no layer passes the
                 largest-disparity setting (2 degrees unless the application chooses, or
                 off) at the viewing distance and - always - nothing behind the surface
                 passes the eye separation (said once in the log); what was drawn is
                 published per panel (StereoState, #103b cbhmd_panel_stereo_state). Pictures (#99a) live in the
                 runtime's Panels as a left and a right RgbaImage, uploaded per eye.
  Tests          tests/drawings.rs (headless with a GPU: redraw only on change, both
                 eyes, playback and cues, wipe, services); tests/stereo_panels.rs (the
                 three stereo forms in both stereo modes, the per-layer shift checked
                 against the formula on the pictures, the comfort limit, the redraw
                 accounting; captures with CODEBRIX_HMD_CAPTURES, costs with
                 CODEBRIX_HMD_STEREO_COSTS); the C# proofs in
                 tests/CodeBrix.WebGpu.VR.Animation.Tests/NativeLinked.

THE SESSION LAYER
--------------------------------------------------------------------------------
crates/codebrix-hmd-session is what stands behind the C interface (crates/codebrix-hmd
only translates C calls and structs, catches panics and keeps the last error):

  * the application's calls become COMMANDS, validated and copied on the calling thread;
    batches (cbhmd_batch_begin/commit, nesting) are applied whole, in one frame, at the
    start of a frame's update (1 ms budget a frame, whole batches only); the queue holds
    64 MiB of command data (a live session's commit waits for room; a headless one fails
    with QUEUE_FULL: step it);
  * the way back is data only: one published frame snapshot per frame, a bounded event
    queue (4096; the oldest log lines go first when it is full) and a statistics block
    (the eye passes' GPU time and the late frames - frames presented at least one refresh late,
    each counted once however late - come from the runtime's frame loop
    through App::frame_timing, once per frame). Nothing ever calls back into the
    application;
  * handles are 64 bits (kind, generation, slot), allocated at once, invalid at once when
    destroyed, their slots reused only after the destroy has been applied;
  * the LOADING STATE (src/loading.rs): begin and end are commands; while up, the world is not
    drawn, models load unpaced, the apply budget is 50 ms; an end when ready waits for every
    model made or failed, every level of detail made, every waiting instance command
    replayed; WARMING then draws the whole world unseen (fade held off, every attached
    drawing redrawn) for at least 3 frames headless / 60 live until a quiet frame and 20
    frames on time (at most 270), then the field fades out (LoadingReady, LoadingEnded);
    late frames under it are counted apart. tests/loading_and_timing.rs proves it on a
    GPU;
  * the per-stage GPU times (src/pass_timer.rs on codebrix_hmd_gpu::PassTimer): stage marks
    (empty render passes writing a timestamp) around the work before the eyes, each eye (one
    figure for both eyes in one pass), the scene's water capture, tone pass and bloom and the
    panels after its own passes, and the runtime's interface pass; the lens correction from
    the display, the 2D redraws from the drawings' own timer. Only one frame in 90 is timed
    live (one in 30 headless): a mark makes the GPU finish what came before it, and marks on
    every frame cost the forest's eyes 0.26 ms and many missed refreshes on the development
    laptop. CODEBRIX_HMD_PASS_TIMING=off switches them off;
  * the CONTROLLER USE (SessionOptions::controller_use, the runtime's ControllerUse): TRACKED
    (aligned by a menu tap; the controllers' LEDs tracked with position tracking on; the taps
    judged and the parked controllers' ghosts always drawn - no option hides them: the
    rule is "alignment required and ghost controllers shown, or no alignment at all")
    or INPUTS ONLY (ready at connection, no pose, nothing parked or drawn, taps align
    nothing, REALIGN removed from the menu and ignored, LEDs not tracked);
  * the PLAY SPACE (codebrix-hmd-runtime playspace.rs): world = rotation(yaw) * room + offset +
    (0, altitude, 0). offset.y is the calibrated eye height above the play space's floor; the
    ALTITUDE (ABI 1.8, #25a cbhmd_playspace_altitude_set, Command::Altitude) lifts that floor
    above the world floor and is changed by nothing else: commands are applied before native
    walking in the same update and walking moves only x and z, so a walking step is never
    lost; a recentre re-calibrates the eye height and keeps the altitude; placing the head and
    cbhmd_playspace_set keep it; CbhmdFrame.altitude reports it. Everything placed relative to
    the wearer follows it at once: controllers, ghosts, head panels, the runtime's plate and
    ring, panels following the gaze (Panels::set_floor: their smoothed height is kept above the
    floor) and an open menu (moved by the change). Tests: codebrix-hmd src/tests.rs (walking
    while the altitude changes every frame loses no step; recentre, place-head and set keep it;
    the frame reports it), runtime playspace.rs, app.rs, panels.rs and menu.rs;
  * the application's font for the library's own text (src/lettering.rs: FontLettering, the
    runtime's Lettering on codebrix_hmd_gpu text, lines 9/7 capitals apart), set by a command
    or, from the very first frame, by SessionOptions::interface_font (queued at open before
    anything else, the loading display's begin included);
  * a LIVE session runs the runtime's headset loop on a render thread of its own (one live
    session per process); the runtime's lines become Log events (no session log file and
    nothing printed: the library does not take over the process's output); a HEADLESS
    session runs one simulated frame per step on the caller's thread (scripted head and
    controllers; with a GPU it renders offscreen, without one only the logic runs: the
    managed tests use that), with the profile's optics or made-up ones.

THE SESSION'S SCENE
--------------------------------------------------------------------------------
A session owns a codebrix_hmd_graphics::Scene and a codebrix_hmd_gpu::GpuContext made on
the device the runtime opened (live: the display's; headless: the offscreen runner's;
without a GPU there is no scene: scene commands are accepted and their handles stay valid,
nothing is drawn, models never become ready). src/scene.rs (SceneBridge):

  * applies the scene commands in the update stage (textures, meshes, lit materials, mesh
    instances, models from CBMD blobs, model instances with their emissive strength,
    culling and shadow flags and morph weights, material textures, levels of detail with
    fade bands, animation, lighting with extra directional lights and image-based light,
    local lights, shadows (the sun's region, strength, split weight and cascade blend, the
    spotlights' strength), environments, sky and skybox, fog, fade, ground, tone mapping and
    the HDR path, bloom, quality (every field, the blended parts' two-pass and sorting
    choices too), vignette, the hemisphere ambient's up direction, animated textures, glow
    layers, particle systems, wave fields, water surfaces and masks - src/scene_effects.rs)
    and keeps the maps from session handles to the scene's ids;
  * textures are made on the CALLING thread once the GPU is up (their mip chains and uploads,
    written in 1 MiB pieces like every large upload: a long write holds the GPU queue's lock
    and made the render thread wait); the frame loop only adds them;
  * keeps the commands that need a model's clips or nodes (animation, node visibility,
    pose overrides) on the instance while its model loads, and replays them in order in
    the frame it becomes ready (a clip played early starts then);
  * makes a level-of-detail instance as the scene's level-of-detail model of its levels'
    models (shared between instances with the same models, distances and hysteresis) and
    ONE scene instance; the first level's first instance stands for the whole; what was
    applied to a level's instance in the frame of its creation moves to the LOD instance;
  * moves instances anchored to the head or a hand every frame (no frame of lag);
  * publishes, after each frame's prepare: the scene's events (ModelReady ->
    ResourceReady/ResourceFailed, ClipFinished), the animation states of every instance
    that was ever animated, the poses of instances with the publish-pose flag, the
    world bounds of instances that moved or became ready, the levels of detail's states, the
    particle systems' and wave fields' states, the environments' sizes, the scene's
    statistics, and - once a ray cast was asked for - what rays can hit (panels and
    instance bounds as the frame drew them).

Rendering order per frame: the scene's prepare (once for both eyes); the frame's work that
does not depend on the eye (Scene::render_shadows: shadow maps, particle and wave-field
compute steps, animated-texture frames, sprite canvases); then the eyes, one of three ways:
  * ONE multiview pass for both eyes (the eye texture's 2-layer array view, multiview_mask
    0b11) when the multiview setting allows it, the device can and the scene's measured
    policy says so: the scene and the application's panels (the panel renderer's multiview
    pipelines);
  * one pass PER EYE (1 or 4 samples; depth Depth32Float): the scene (hidden-area mask, opaque
    models and meshes, ground, sky, blended parts, glows, particles) and the panels,
    depth-tested against the scene;
  * the scene's OWN passes per eye when it needs them (the HDR path with its tone pass and
    bloom; water with its per-eye capture): Scene::render_eye_then, then the panels in a
    pass of their own against the scene's depth (resolved to one sample first under MSAA);
then the runtime's own pass: the controllers in the hand and the comfort vignette, the
application's FADE (Control::fade), then the parked controllers with their arrows and ghosts,
the pointer rays, the central plate and the menu (what the wearer needs while activating or
in the menu stays over the fade); then the display's lens
correction.

MULTIVIEW (single-pass stereo). The setting is 0 automatic, 1 off, 2 on (CbhmdSessionOptions
and CbhmdRuntimeSettings; it may change while the session runs). Automatic uses the graphics
crate's policy (one pass from 64 000 triangles per eye, back below 48 000, never on the HDR
path or with water) and falls back to two passes by itself where the device lacks
Features::MULTIVIEW. When it may be used, the fixed one-pass pipelines are made at once and the
model loading thread makes the models' one-pass twins with their pipelines, so the switch in
the middle of a walk makes no pipeline on the render thread. The headless sessions' offscreen
runner renders into ONE 2-layer eye texture as the headset display does (and asks for
multiview where the GPU has it), so headless pictures and timings follow the live path.

Diagnostics of the session layer (environment variables, read when a session opens; for
maintainers, not for applications): CODEBRIX_HMD_SLOW_FRAME_MS=4 adds a Log event for every
frame whose update or render took longer on the CPU (with the stages: panels, models ready,
prepare and its own stages, recording, publishing, and the pipelines made on the render
thread) and for every missed refresh; CODEBRIX_HMD_MULTIVIEW=auto|off|on overrides the
application's multiview setting (to measure both modes with the same program).
A model blob does not count against the command queue's capacity (it goes to the
loading thread as it is); a headless batch larger than the whole capacity is let through.

Fonts (src/fonts.rs) are process-wide, made from bytes, at a location of a variable font's
design space when variations are given (codebrix_hmd_gpu Font::from_collection_with_variations:
shaping, advances, outlines and metrics of that instance); handle 1 is the runtime's 5 x 7
dot font (text panels, and the library's own prompts and menu until the application hands it
another font). Text panels and text
textures are drawn on the CALLING thread with codebrix_hmd_gpu::text::render_paragraph,
the same engine that answers the measuring calls.

tests/scene_routing.rs drives a headless session WITH a GPU through the routing (a model
played before it is ready, published states and times, a once-clip's event, a
cross-fade's weights, a level of detail made in the creating batch, a model's destroy
taking its instances, a mesh drawn in front of the head, textures, grounds and a text
panel ready); it uses the graphics crate's test figure and test CBMD writer (by #[path])
and prints SKIPPED without a GPU.

A short device-present check of a live session (it lights the headset's screens and blanks
the laptop's for about a second at open and close; nobody needs to wear the headset):

  cargo run --release --offline -p codebrix-hmd-session --example live_check -- \
      --profile ../src/CodeBrix.WebGpu.VR.SamsungOdyssey/Profiles/samsung-hmd-odyssey.profile.json

A device-present measurement of one model (a temple, for example) at a fixed render scale, in
either multiview mode (CODEBRIX_HMD_MULTIVIEW=off|on|auto): the GPU and CPU time a second,
the share of one-pass frames and the missed refreshes (MODEL.cbmd: a blob the managed model
loader wrote):

  CODEBRIX_HMD_MULTIVIEW=auto cargo run --release --offline -p codebrix-hmd-session \
      --example live_scene_cost -- --profile PROFILE.json --blob MODEL.cbmd --seconds 20 --scale 0.75

THE SHIPPED LIBRARY
--------------------------------------------------------------------------------
WHAT IS BUILT. libcodebrix_hmd.so, the cdylib of crates/codebrix-hmd: the one native
library an application loads, shipped by the CodeBrix.WebGpu.VR.LinuxX64 package in
runtimes/linux-x64/native/ with LICENSE-CodeBrixHmd.txt beside it. Its C interface is
crates/codebrix-hmd/include/codebrix_hmd.h; specs/expected-exports.txt is the exact set
of symbols it exports, and linux/pins.env (ABI_VERSION) and the header state its ABI
version. The functions (numbered #N in the header's comments) cover: library,
sessions, frames, events, statistics, batches, play space and locomotion, controllers,
activation and menu, the loading display and the interface font, fonts and text, textures
and animated textures, models and their material textures, instances and morph weights,
levels of detail and their states, animation, meshes and materials, the scene's look, local
lights, shadows, environments, bloom, glow layers, particle systems, water, panels with RGBA
pictures - one or one per eye -, native text, textures or sprite lists, 2D drawings on
panels with their clocks, wipes and stereo forms, the 2D drawing services, ray casts, the
headless step. cbhmd_abi_version() returns (major << 16) | minor; the managed side refuses a
library of another major or an older minor. The crate depends on codebrix-hmd-session, and
through it on the runtime, display, tracking, wmr, vio, constellation, vision, core, profile,
record, hidraw, v4l2, gpu, graphics and animation (never codebrix-hmd-audio, never a tool).

Two more things keep the build honest:
  * the licence text is composed from the crate GRAPH (cargo tree), not from what
    happens to be linked (THE LICENCE TEXT OF THE LIBRARY);
  * the LINK PROBE, crates/codebrix-hmd/examples/link_probe.rs, is a small program that
    links the whole runtime as an executable (the headset loop with display, wgpu,
    tracking, cameras and controllers). It is built in the same container with the same
    toolchain and held to the same rules as the library (system libraries only, glibc no
    newer than 2.28); it is never shipped. (Linking an executable exposes symbol versions
    that a shared library leaves unresolved until it runs: glibc's gettid() wrapper, for
    one, needs glibc 2.30, so codebrix-hmd-v4l2 makes the system call itself.)

The crate has NO dev-dependency with codebrix-hmd-profile's `testing` feature: the
container compiles the link probe (an example takes the dev-dependencies) together with
the library, and that feature embeds a file from outside hmd-native-tools/, which the
container's staged copy does not hold. Its tests read the profile at run time instead.

HOW. The shipped library is built ONLY by linux/build.sh, never on a development machine
(builds on a development machine are for development and testing only):

  ./linux/build.sh                          build, gate, adopt (needs podman only)
  ADOPT=0 ./linux/build.sh                  build and gate, adopt nothing
  FORCE_IMAGE_REBUILD=1 ./linux/build.sh    rebuild the build image first

  1. IMAGE: codebrix-hmd-build-x86_64 (linux/Containerfile.x86_64) is the digest-pinned
     manylinux_2_28_x86_64 base image (glibc 2.28) plus rustup and exactly Rust
     RUST_TOOLCHAIN, profile minimal, target x86_64-unknown-linux-gnu only. Nothing else
     is added: no crate of the graph (or its build dependencies) compiles C code or runs
     bindgen, pkg-config or cmake (their build scripts only set cfg flags), so the base
     image's own C toolchain - cc as Rust's linker driver, binutils - is all a build
     needs. build.sh builds the image the first time and reuses it after that; it stops
     when the image's Rust differs from pins.env. Rebuild it deliberately with
     FORCE_IMAGE_REBUILD=1 after changing a pin.
  2. STAGE: a COPY of what the compile needs (the repository's LICENSE and, from this
     folder, the workspace, .cargo/, crates/, tools/ - cargo loads every member's
     manifest - vendor/, licenses/, specs/, linux/, THIRD-PARTY-NOTICES.txt) goes to
     build-scratch/linux/stage/ and is mounted READ-ONLY at /work, so edits in the
     working tree during a build cannot disturb it. The target folder starts empty: every
     build compiles everything from scratch.
  3. COMPILE (linux/container-build.sh, podman run --network none --pull=never): proves
     there is no network interface; proves the image's cargo home holds no registry, git
     checkout or configuration (and still holds none afterwards: nothing was fetched);
     checks the licence text (compose-license-codebrixhmd.sh --check); runs
     `cargo build --release --locked --offline -p codebrix-hmd --lib --example link_probe`
     from the vendored crates only, with the source paths remapped to hmd-native-tools/;
     fails on any warning; strips the library (--strip-unneeded) and keeps the unstripped
     twin; writes BUILD-INFO.txt with every pin, the toolchain versions, the content hash
     of the source tree (the workspace manifest and lock, .cargo/config.toml, crates/) and
     of the vendored set. The build stamp in codebrix_hmd_build_info() is
     "source <the first 16 hex digits of that source hash>", passed to the crate's
     build.rs as CODEBRIX_HMD_BUILD_STAMP (a development build says "unstamped").
  4. GATE (linux/container-gate.sh, in the pinned BASE image itself, --network none). It
     FAILS the build unless: the file is an x86-64 ELF64 shared object with SONAME
     libcodebrix_hmd.so; its exported dynamic symbols are exactly
     specs/expected-exports.txt (no Rust std or crate symbol); the highest GLIBC symbol
     version it requires is <= 2.28 (printed); NEEDED is a subset of libc.so.6,
     libm.so.6, libgcc_s.so.1, ld-linux-x86-64.so.2, libdl.so.2 and libpthread.so.0 (the
     last two because glibc 2.28 keeps dlopen and the pthread functions there; glibc 2.34
     moved them into libc.so.6); ldd -r finds nothing undefined; the stack is not
     executable, there is no TEXTREL and no RPATH/RUNPATH; no path of the build machine is
     embedded (strings of the file and of the twin's decompressed debug information: no
     /home/, /root/, /tmp/ - except the X server's socket folder /tmp/.X11-unix/, a
     constant of the X11 client code - /work/, cargo or rustup home); stripped file and twin share
     one build-id; the compile recorded no network and a clean cargo home; the licence
     text beside it is licenses/LICENSE-CodeBrixHmd.txt byte for byte; linux/smoke-test.c,
     compiled there against the header (whose _Static_asserts pin every struct's size),
     dlopens the file, resolves every function of the header and calls them: the ABI
     version (pins.env ABI_VERSION), the build information naming wgpu 29.0.3
     and this build's stamp, and a HEADLESS session without a GPU opened, stepped, given a
     batch, a panel picture, a dot-font text panel, a mesh, a material, a mesh instance, the
     lighting, a local light, a particle system, a ray cast, a 2D drawing (its playback clock
     published, a malformed description refused, a panel showing it), a geometry request
     (two squares combined), the loading display up, ended and gone, the dot font as the
     library's own text and its (no) axes, refused a bad mesh, a light
     without a range and a bad argument (with its reason), ended without being freed (twice)
     and closed - the
     session layer really running on the glibc 2.28 userland. The link probe must pass the
     NEEDED, glibc, RPATH and path checks too, and run there.
  5. ADOPT: the library and its licence text go to
     ../src/CodeBrix.WebGpu.VR.LinuxX64/runtimes/linux-x64/native/, the twin to
     unstripped/linux-x64/. Before that, the new file is compared with the one already
     adopted: the build is reproducible, so the same source gives the same bytes, and a
     difference means the source, the vendored set or a pin changed. Then record the build
     in BUILD-PROVENANCE.txt from output/linux-x64/BUILD-INFO.txt.

Every pin (base image and digest, Rust version and commit, target, the remap flag, the
glibc ceiling, the allowed libraries, the file names) is in linux/pins.env and is echoed
into BUILD-INFO.txt. The release profile is the workspace's (opt-level 3, debug
information on, no LTO); the scripts strip, cargo never does.

WHAT USES THE NETWORK. Only building the image: rustup and the toolchain (and the base
image, pulled by its digest, if it is not on the machine). The compile and the gate never
do (--network none, proved inside), nothing is ever fetched from crates.io, and no cargo
cache volume exists. revendor.sh is the only other script that may use the network
(VENDORED CRATES).

THE LICENCE TEXT OF THE LIBRARY
--------------------------------------------------------------------------------
licenses/LICENSE-CodeBrixHmd.txt ships beside the library.
licenses/compose-license-codebrixhmd.sh composes it, deterministically (sorted, no
dates, no machine paths):
  PART 1  this project's licence: the repository's LICENSE (Apache-2.0), verbatim;
  PART 2  the ported code: sections 1 to 4, 7 and 12 to 14 of THIRD-PARTY-NOTICES.txt,
          verbatim (Monado and the OpenHMD cross-check, BSL-1.0; linuxvideo, 0BSD; the 2D
          crate's code from vello, Apache-2.0, with Skia's sweep angle, BSD-3-Clause; the
          feTurbulence reference code of SVG 1.1, W3C Document License; the 3D scene's
          three published tone curves, MIT, CC0 and Apache-2.0);
  PART 3  every third-party crate of the library's graph for x86_64-unknown-linux-gnu -
          `cargo tree -p codebrix-hmd -e normal,no-proc-macro`: normal dependencies;
          build scripts, build-only crates and procedural macros run while compiling and
          are not part of the library - with its version, its declared SPDX expression,
          the licence it is used under and the licence text(s) taken FROM ITS VENDORED
          FOLDER (plus any COPYRIGHT or NOTICE file it publishes), grouped by licence,
          identical texts printed once. The crates that publish no licence file
          (gpu-descriptor, gpu-descriptor-types and profiling: MIT; spirv: Apache-2.0;
          hexf-parse: CC0-1.0) get the standard text from licenses/texts/ with their
          authors from their manifest, and the file says so.
The graph is recorded in the last column of licenses/crates.tsv ("in libcodebrix_hmd").

  licenses/compose-license-codebrixhmd.sh --check       the file is current and the
                                                        column equals the graph
  licenses/compose-license-codebrixhmd.sh --update-tsv  after a dependency change:
                                                        rewrite the column, then the file

It fails when a crate of the graph has no row in crates.tsv, a verdict that is not
"accepted", a licence outside the cleared set (MIT, Apache-2.0, BSD-2-Clause,
BSD-3-Clause, 0BSD, Zlib, ISC, Unicode-3.0, CC0-1.0), or no licence text; and when
codebrix-hmd-audio or a tool appears in the graph. The build runs --check inside the
container, and the gate compares the shipped copy byte for byte. licenses/ is -text in
.gitattributes: some crates publish their licence files with CRLF line endings, kept as
published.

LICENCES
--------------------------------------------------------------------------------
This code is Apache-2.0 (the repository's LICENSE). Ported code and published methods:
THIRD-PARTY-NOTICES.txt and UPSTREAM.txt. Third-party crates: THIRD-PARTY-NOTICES.txt
section 6 and licenses/crates.tsv. What ships with the native library:
licenses/LICENSE-CodeBrixHmd.txt (THE LICENCE TEXT OF THE LIBRARY).
