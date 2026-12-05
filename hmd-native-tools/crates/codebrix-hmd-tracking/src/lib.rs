//! Live tracking: the head's orientation and position and the motion controllers'
//! poses, with one owner of the headset's sensors.
//!
//! This crate sits above `codebrix-hmd-core` (the fast orientation path, the controllers'
//! orientation tracking), `codebrix-hmd-record` (sensor sources and recording),
//! `codebrix-hmd-vio` (the visual-inertial head tracker), `codebrix-hmd-constellation`
//! (finding the controllers' LEDs and solving their poses) and `codebrix-hmd-wmr` (the
//! driver of the Windows Mixed Reality headset and controllers, and the LED timesync
//! protocol) and joins them into what a running application needs; none of them depends
//! on it. Its users are `codebrix-hmd-runtime` (the application runtime) and the
//! maintainer tools `hmd-tool` and `hmd-demo`. The coordinate convention is
//! codebrix-hmd-core's throughout: right-handed, +X right, +Y up, -Z forward; the head
//! tracker's world and the render world are both gravity-aligned and differ only in
//! heading and origin (see [`fusion`]).
//!
//! The story in one paragraph: one thread reads the headset (motion sensor at 1000
//! samples a second, the two tracking cameras); every motion report drives the fast
//! orientation filter at once, and the same events fan out to the visual-inertial
//! tracker (room-tracking frames only), to an optional recorder and, when the
//! controllers' positions are tracked, to the controller position tracker (the
//! short-exposure controller frames, in which the controllers' LEDs are pulsed in step
//! with the exposures by the LED sync). A second set of threads finds and drives the
//! Bluetooth motion controllers and tracks their orientation from their own motion
//! sensors; the controller position tracker joins the two, so that each controller's
//! pose comes from its LEDs where the cameras see them and from its motion sensor in
//! between. The render thread only reads the newest results and predicts them to the
//! photon time; it never waits for image processing. A controller is never active
//! until its MENU button is tapped and the cameras confirm the tap (the menu button
//! alignment rule, [`controllers`] and [`controller_position`]).
//!
//! # Modules, in reading order
//!
//! * [`source`]: the single reader of the sensors and the fan-out (also which frames go
//!   where, and the clocks).
//! * `tracker` ([`HeadTracker`]): the whole pipeline behind one handle; the threads.
//! * [`worker`]: the visual-inertial tracker's thread and the gyroscope bias hand-over.
//! * [`fusion`]: the head position shown to the renderer.
//! * [`controllers`]: the controllers in a live application: discovery, calibration,
//!   orientation, parking and activation, heading alignment, the per-frame view.
//! * [`controller_position`]: the controllers' positions from their LEDs, fused with
//!   their motion sensors; what a MENU tap is judged by.
//! * [`led_sync`]: the loops that keep each controller's LED pulses on the short
//!   exposures and their brightness in range.
//! * [`sync_timeline`], [`led_session`]: the LED loops' history file, and the scripted
//!   hardware session that measures how a controller's LEDs answer the timesync.
//! * [`offline`], [`cpu`], [`synthetic_controllers`]: running the pipeline without a
//!   display, scheduler counters, scripted controllers for tests.
//!
//! # Architecture
//!
//! [`HeadTracker::start`] opens a [`HeadsetSource`] (normally
//! [`codebrix_hmd_record::LiveHeadset`]: motion sensor, head-tracking cameras,
//! automatic exposure) on codebrix-hmd-core's tracking thread, wrapped as a
//! [`codebrix_hmd_core::Headset`] by [`SourceHeadset`]. That thread is the only
//! reader of the sensors:
//!
//! * **Fast path** (`hmd-tracking` thread): every motion sensor report goes
//!   straight to codebrix-hmd-core's [`TrackingService`](codebrix_hmd_core::TrackingService)
//!   loop: the same orientation filter at the sensor's 1000 samples per
//!   second, the same clock mapping and prediction, wear sensor, lens
//!   separation and buttons as with the bare driver. It never waits for
//!   image processing: after reading a report it only hands events on.
//! * **Tracker** (`hmd-vio` thread): every event goes through a channel to
//!   the visual-inertial tracker; camera frames are skipped for it while it
//!   is still busy with [`HeadTrackerConfig::max_frames_in_flight`] earlier
//!   ones, and it gets no controller-tracking (short exposure) frames. It
//!   publishes its newest output after every motion report, and
//!   while it tracks well it hands its gyroscope bias estimate to the fast
//!   path ([`BiasHandover`]), whose own filter can only learn the bias about
//!   the vertical axis while the headset rests.
//! * **Recorder** (optional, its own writer thread): every event is pushed
//!   into the recorder's bounded queue (never blocking), so a live session
//!   can be replayed later through exactly this code (a [`codebrix_hmd_record::Replay`]
//!   is a [`HeadsetSource`] too). The writer runs at the lowest priority
//!   (`codebrix_hmd_record::WriterOptions::background`): on a busy machine it falls
//!   behind (and, past its queue, drops and counts) rather than delay the
//!   render and sensor threads.
//! * **Scheduling.** The sensor-reading thread (and the render threads of
//!   hmd-demo and `codebrix-hmd-runtime`) ask for a short time slice
//!   ([`cpu::make_current_thread_responsive`]), so they get a CPU as soon as
//!   they wake even when other programs keep every CPU busy.
//! * **Fusion** (the render thread, [`HeadTracker::render_pose`]): the fast
//!   path's predicted orientation unchanged, and the position from
//!   [`PoseFusion`] (see [`fusion`] for the design and its guarantees).
//!
//! [`HeadTracker::rotation_only`] wraps a plain
//! [`TrackingService`](codebrix_hmd_core::TrackingService) for headsets without
//! cameras (or with position tracking off): the position stays at the
//! origin.
//!
//! [`offline::run_render_loop`] drives a tracker like the demo's render
//! loop, without a display; with [`RealTime`] and [`DropFrames`] it checks
//! the live path on recordings and synthetic data, and with its late-latch
//! timing it measures the scheduling the render thread gets while the
//! pipeline (and a recorder) runs. [`cpu`] reads the per-thread scheduler
//! counters and the load of the rest of the system that explain late frames.
//!
//! [`controllers::ControllerManager`] finds, calibrates, tracks and drops motion
//! controllers on a thread of its own and gives the render loop a cheap per-frame view of
//! both hands (rotation from each controller's motion sensor, a stand-in position until a
//! [`controllers::ControllerPositionSource`] supplies measured ones);
//! [`synthetic_controllers`] provides scripted controllers for tests and self-tests.
//!
//! [`controller_position::ControllerPositionTracker`] tracks the controllers' positions from
//! their LEDs in the same camera frames (room-tracking frames, or the short-exposure
//! controller frames, two of every three frames with the cameras at 90 frames per second,
//! or both), on a thread of its own fed by the same single sensor reader, the head
//! tracker's poses and the controller manager's motion samples; it plugs into the
//! controller manager as its position source
//! ([`HeadTrackerConfig::controller_position`]). The head tracker's own inputs are
//! unchanged by it: frame sets marked as controller frames never reach the head tracker
//! (frame sets of unknown kind do, as room frames: see [`source`]). The short frames are
//! the ones that work: positions from the room frames were OBSERVED to be unusable for
//! the controllers (see [`controller_position`]).
//!
//! The menu button alignment rule lives in [`controllers`]: a controller is never active
//! until its MENU tap is accepted, the tap judged by the newest LED pose that
//! [`controller_position`] found of it (translucent ghost controllers show where the
//! cameras see a parked controller), and its heading afterwards set only by HOLD TO
//! STRAIGHTEN, by STRAIGHTEN ON RETURN after 15 s out of view, or by REALIGN; the LED
//! poses also teach each controller's motion sensor its gyroscope bias about the
//! vertical, which stops the drawn heading drifting.
//!
//! [`led_sync`] makes the controllers' LEDs pulse inside the short exposures (the
//! timesync protocol itself is in `codebrix_hmd_wmr::controller::led`) and runs, per controller,
//! the loops that find the pulse phase and steer the LED intensity; [`led_session`] is
//! the scripted hardware session (`hmd-tool led-session`, `led-check`) that measures
//! the LEDs' behaviour, and its analysis; [`sync_timeline`] writes the loops' history
//! (`NAME-sync.txt`) during live sessions.

#![warn(missing_docs)]

pub mod controller_position;
pub mod controllers;
pub mod cpu;
pub mod fusion;
pub mod led_session;
pub mod led_sync;
pub mod offline;
pub mod source;
pub mod sync_timeline;
pub mod synthetic_controllers;
mod tracker;
pub mod worker;

pub use fusion::{FusedPosition, FusionConfig, FusionInput, FusionStats, PoseFusion, PositionMode, TrackerSample};
pub use source::{DropFrames, HeadsetSource, PipelineStats, RealTime, RecordTarget, SourceHeadset};
pub use tracker::{HeadTracker, HeadTrackerConfig, RenderPose, StopReport};
pub use worker::{BiasHandover, TrackerWindow};
