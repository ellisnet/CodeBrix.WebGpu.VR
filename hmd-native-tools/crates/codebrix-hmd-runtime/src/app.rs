//! What an application supplies to the runtime ([`App`]) and what it gets back each frame
//! ([`Control`], [`EyeView`], [`EyeTargets`]).
//!
//! The contract in one paragraph: the runtime calls [`App::init_gpu`] once, then, every
//! frame and on the render thread, [`App::update`] (with the frame's [`FrameInput`]; the
//! application changes its [`Control`]: the play space, requests to the runtime, what the
//! runtime's interface shows), then [`App::render`] (it records its eye passes for the
//! [`EyeView`]s the runtime formed from the play space and the head pose; the runtime draws
//! its own interface over them and hands everything to the display), then the timing
//! callbacks. Nothing in this module talks to the device. In the shipped library the
//! application is the session layer's runtime application (`codebrix-hmd-session`), which
//! applies the managed side's commands in its update.
//!
//! Eye and world coordinates follow `codebrix_hmd_core`: +X right, +Y up, -Z forward; the
//! projections are right-handed with depth 0 at the near plane and 1 at the far plane.

use codebrix_hmd_core::glam::{Mat3, Mat4, Vec3};
use codebrix_hmd_core::{Fov, Pose, StereoOptics, view_matrix};
use codebrix_hmd_display::wgpu;

use crate::activation::ActivationSettings;
use crate::input::FrameInput;
use crate::menu::MenuSetup;
use crate::playspace::PlaySpace;

/// Near and far clipping distances of the eye projections, metres.
pub const NEAR_FAR: (f32, f32) = (0.05, 400.0);

/// The GPU an application renders with.
#[derive(Clone, Copy)]
pub struct Gpu<'a> {
    /// The device.
    pub device: &'a wgpu::Device,
    /// Its queue.
    pub queue: &'a wgpu::Queue,
    /// The eye textures' format.
    pub eye_format: wgpu::TextureFormat,
    /// The headset's lens optics (fields of view, what each eye can see through its lens),
    /// for example to mask the parts of the eye images the lenses never show.
    pub optics: Option<&'a StereoOptics>,
    /// The GPU's name (the adapter's).
    pub adapter_name: &'a str,
    /// The eye textures' size, pixels (each eye; known before the first frame).
    pub eye_texture_size: (u32, u32),
}

/// What one eye sees from where.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EyeView {
    /// World to clip space (`projection * view`).
    pub view_proj: Mat4,
    /// World to eye.
    pub view: Mat4,
    /// Eye to clip space (depth 0 at the near plane, 1 at the far plane).
    pub projection: Mat4,
    /// Rotation from eye axes to world axes.
    pub eye_to_world: Mat3,
    /// Tangents of the eye image's edges: left, right, up, down.
    pub fov_tangents: [f32; 4],
    /// Eye position in the world.
    pub position: Vec3,
}

/// The eye views for a head pose in the world: `eye_poses` are the eyes in the head (with
/// the eye separation in use), `fovs` their fields of view.
pub fn eye_views(head_world: &Pose, eye_poses: &[Pose; 2], fovs: [Fov; 2]) -> [EyeView; 2] {
    [0usize, 1].map(|i| {
        let fov = fovs[i];
        let in_world = head_world.mul_pose(&eye_poses[i]);
        let (view, projection) = (view_matrix(&in_world), fov.projection(NEAR_FAR.0, NEAR_FAR.1));
        EyeView {
            view_proj: projection * view,
            view,
            projection,
            eye_to_world: Mat3::from_quat(in_world.orientation),
            fov_tangents: fov.tangents().map(|t| t as f32),
            position: in_world.position,
        }
    })
}

/// The eye views of `optics` with its calibrated eye separation.
pub fn optics_eye_views(optics: &StereoOptics, head_world: &Pose) -> [EyeView; 2] {
    let poses = optics.eye_poses_with_separation(optics.eye_separation());
    eye_views(head_world, &poses, [optics.eyes[0].fov, optics.eyes[1].fov])
}

/// Where one frame's eye images go.
///
/// With a dynamic render scale ([`crate::scale`]) the eye textures are made at the largest
/// scale and each frame renders only into their top-left `viewport` (the lens correction
/// samples just that part): an application sets its passes' viewport to
/// (0, 0, `viewport.0`, `viewport.1`) and keeps its depth buffer at `size`. With a fixed
/// scale `viewport` equals `size`.
pub struct EyeTargets<'a> {
    /// Size of each eye texture, pixels.
    pub size: (u32, u32),
    /// The part of each eye texture to render into this frame (from the top-left corner),
    /// pixels.
    pub viewport: (u32, u32),
    /// Left and right eye texture views (2D views of the eye texture's layers 0 and 1).
    pub views: [&'a wgpu::TextureView; 2],
    /// A 2D-array view of both eyes' layers (layer 0 the left eye), for drawing both eyes in ONE
    /// multiview pass (`multiview_mask` 0b11) when the device has `wgpu::Features::MULTIVIEW`
    /// (`None`: the eyes are separate textures, or the device cannot).
    pub array_view: Option<&'a wgpu::TextureView>,
    /// GPU timestamp writes for each eye's render pass (`None`: none), so the runtime can
    /// measure the scene's GPU time.
    pub timestamps: [Option<wgpu::RenderPassTimestampWrites<'a>>; 2],
}

impl EyeTargets<'_> {
    /// Sets `pass`'s viewport to this frame's part of the eye texture.
    pub fn set_viewport(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_viewport(0.0, 0.0, self.viewport.0 as f32, self.viewport.1 as f32, 0.0, 1.0);
    }
}

/// What the application may change from [`App::update`]: the play space (locomotion), and
/// requests to the runtime.
#[derive(Debug, Clone, PartialEq)]
pub struct Control {
    /// Room to world. The runtime adjusts it on a recentre (keeping the world where it
    /// was, re-calibrating the eye height above the play space's floor, keeping the
    /// altitude); the application moves, turns and lifts it.
    pub space: PlaySpace,
    /// The eye height (metres above the world floor) the floor is calibrated to at every
    /// recentre: the standing (or seated) eye height of the player.
    pub calibrated_eye_height: f32,
    /// While true, menu-button taps go to the application ([`crate::MenuSignal::tap`])
    /// instead of aligning the controllers (for example while a menu of its own is open).
    /// While the runtime's menu is open, taps go to it anyway (they close it).
    pub capture_menu_taps: bool,
    /// Set to end the run cleanly (display closed, tracking stopped, devices released).
    pub quit: bool,
    /// Set to ask for a recentre (done before the next frame; reset by the runtime).
    pub recentre: bool,
    /// Set to park every controller again so that the wearer aligns each anew by its menu
    /// tap, as at the start (REALIGN; done before the next frame; reset by the runtime).
    /// The application should keep menu taps uncaptured while controllers are parked.
    pub realign: bool,
    /// The runtime's hold-MENU menu: its entries, title, hint and whether a hold opens it
    /// ([`crate::menu`]; the three built-ins by default).
    pub menu: MenuSetup,
    /// Set to close the menu without a choice (done in the next frame; reset by the
    /// runtime).
    pub menu_close: bool,
    /// What the runtime shows of the controllers' activation flow ([`crate::activation`];
    /// everything by default).
    pub activation: ActivationSettings,
    /// The comfort vignette's strength this frame, 0 (none) to 1: four dark boards closing
    /// in around the view, drawn by the runtime ([`crate::activation::comfort`]).
    pub vignette: f32,
    /// A colour over the whole view this frame (linear rgb, amount 0 to 1), drawn by the
    /// runtime's interface over the application's picture, the controllers in the hand and the
    /// comfort vignette, and UNDER what the wearer needs while controllers are activated or the
    /// menu is used (parked controllers with their arrows and ghosts, the pointer rays, the
    /// central plate, the menu and its ring) - as the forest game laid its transport fade over
    /// its view and controllers. 0 amount: none.
    pub fade: [f32; 4],
    /// The eye separation for the stereo views, changed while running (`None`: as the run
    /// was started with, [`crate::RuntimeArgs::eye_separation`]); followed smoothly.
    pub eye_separation: Option<crate::settings::EyeSeparation>,
    /// Whether putting the headset on recentres, changed while running (`None`: as the run
    /// was started with).
    pub recentre_on_put_on: Option<bool>,
    /// The LOADING DISPLAY this frame (`None`: none): a field of one colour over the whole view
    /// with an optional line, drawn by the runtime's interface over everything else; while it is
    /// asked for, the activation flow waits, menu taps align nothing, the menu cannot be opened
    /// and the dynamic render scale is held ([`crate::activation::loading`]).
    pub loading: Option<crate::activation::loading::LoadingDisplay>,
    /// The font of the runtime's own text (plate, hints, connection messages, menu, loading line;
    /// `None`: the built-in dot font): see [`crate::lettering`].
    pub lettering: Option<crate::lettering::LetteringRef>,
    /// What the application uses the controllers for ([`crate::input::ControllerUse`]; set before
    /// the run starts, not changed while it runs).
    pub controller_use: crate::input::ControllerUse,
    /// The cameras judge menu taps (camera position tracking with the controllers' LEDs is on):
    /// set by the runtime. Off, a tap is accepted as it comes and no ghost can be drawn; the
    /// plate then asks to point the controller straight ahead instead.
    pub taps_judged: bool,
}

impl Control {
    /// A control for a player whose eyes are `eye_height` metres above the floor.
    pub fn new(eye_height: f32) -> Self {
        Self {
            space: PlaySpace::new(eye_height),
            calibrated_eye_height: eye_height,
            capture_menu_taps: false,
            quit: false,
            recentre: false,
            realign: false,
            menu: MenuSetup::default(),
            menu_close: false,
            activation: ActivationSettings::default(),
            vignette: 0.0,
            fade: [0.0; 4],
            eye_separation: None,
            recentre_on_put_on: None,
            loading: None,
            lettering: None,
            controller_use: crate::input::ControllerUse::Tracked,
            taps_judged: true,
        }
    }

    /// Keeps the world where it was over a recentre: `head_world_before` is the head's
    /// world pose just before, `head_room_after` the head's room pose just after (heading
    /// straight ahead, at the room origin). The floor is re-calibrated: the head is put
    /// [`calibrated_eye_height`](Self::calibrated_eye_height) above the play space's floor
    /// (plus whatever its room height is). The play space's
    /// [`altitude`](crate::playspace::PlaySpace::altitude) is KEPT: a recentre in the air does
    /// not drop the wearer to the ground (it never touched the altitude, so nothing here has
    /// to restore it).
    pub fn keep_world_over_recentre(&mut self, head_world_before: &Pose, head_room_after: &Pose) {
        self.space.set_eye_height(self.calibrated_eye_height);
        let heading = crate::playspace::heading_of(head_world_before.orientation);
        self.space.place_head(head_room_after, head_world_before.position, heading);
    }
}

/// Stage marks for timing a frame's GPU work ([`App::pass_marks`]): the runtime calls
/// [`mark`](Self::mark) with [`INTERFACE_STAGE`] before its interface pass and [`IDLE_STAGE`] after
/// it, in the interface's command encoder.
pub trait PassMarks: Send + Sync {
    /// Marks the start of `stage` at this point of `encoder`.
    fn mark(&self, encoder: &mut wgpu::CommandEncoder, stage: u8);
}

/// The stage number of the runtime's interface pass (as `codebrix_hmd_gpu::pass_timer::stage`).
pub const INTERFACE_STAGE: u8 = 7;
/// The stage number of a gap that belongs to no stage.
pub const IDLE_STAGE: u8 = u8::MAX;

/// A VR application on the runtime. The runtime opens the headset (or runs offscreen),
/// tracks the head and the controllers, and calls, once per frame, [`update`](Self::update)
/// then [`render`](Self::render).
pub trait App {
    /// Lines printed at the start (for example the controls), each a line of text.
    fn start_lines(&self) -> Vec<String> {
        Vec::new()
    }

    /// The GPU is ready: create pipelines and buffers. Not called when running offscreen
    /// without a GPU (tests); [`render`](Self::render) is then never called either.
    fn init_gpu(&mut self, gpu: &Gpu<'_>);

    /// Advances the application by one frame.
    fn update(&mut self, input: &FrameInput, control: &mut Control);

    /// Records both eyes' rendering (one render pass per eye) for the views given (already
    /// in the world: the play space is applied).
    fn render(&mut self, gpu: &Gpu<'_>, targets: EyeTargets<'_>, views: &[EyeView; 2]) -> wgpu::CommandBuffer;

    /// The frame loop's timing of a finished frame, once per frame after it was submitted:
    /// `gpu_ms` the GPU time of the application's eye passes measured since the last call (the
    /// newest, if any arrived; read-backs come a frame or two late), `missed` whether the
    /// display showed this frame a refresh late (always `false` offscreen and while a live
    /// run warms up). For applications that report their own statistics.
    fn frame_timing(&mut self, gpu_ms: Option<f64>, missed: bool) {
        let _ = (gpu_ms, missed);
    }

    /// The display's lens correction took `ms` of GPU time (a measurement that came back since
    /// the last call; live only). For applications that report their own statistics.
    fn lens_timing(&mut self, ms: f64) {
        let _ = ms;
    }

    /// Where the runtime marks the stages of its own work in a frame (its interface pass), for an
    /// application that times the stages of its frames ([`PassMarks`]); None: not marked.
    fn pass_marks(&self) -> Option<std::sync::Arc<dyn PassMarks>> {
        None
    }

    /// Lines for the once-a-second status output.
    fn status_lines(&self) -> Vec<String> {
        Vec::new()
    }

    /// Lines for the summary at the end.
    fn summary_lines(&self) -> Vec<String> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use codebrix_hmd_core::glam::Quat;

    #[test]
    fn recentring_keeps_the_world_and_recalibrates_the_floor() {
        let mut c = Control::new(1.6);
        c.space.yaw = 0.5;
        c.space.offset = Vec3::new(4.0, 1.6, 2.0);
        // Before: the head 30 cm lower than at the last recentre, turned 1 rad.
        let head_room = Pose::new(Quat::from_rotation_y(1.0) * Quat::from_rotation_x(-0.2), Vec3::new(0.2, -0.3, 0.1));
        let before = c.space.pose_to_world(&head_room);
        // After: room heading 0, at the origin; pitch kept.
        let after_room = Pose::new(Quat::from_rotation_x(-0.2), Vec3::ZERO);
        c.calibrated_eye_height = 1.25;
        c.keep_world_over_recentre(&before, &after_room);
        let after = c.space.pose_to_world(&after_room);
        assert!((after.position.x - before.position.x).abs() < 1e-5);
        assert!((after.position.z - before.position.z).abs() < 1e-5);
        assert!((after.position.y - 1.25).abs() < 1e-5);
        assert!(after.orientation.angle_between(before.orientation) < 1e-4);
    }

    /// A recentre in the air re-calibrates the eye height and KEEPS the altitude: the head
    /// stays at its height above the play space's floor plus the altitude.
    #[test]
    fn recentring_in_the_air_keeps_the_altitude() {
        let mut c = Control::new(1.6);
        c.space.offset = Vec3::new(-2.0, 1.6, 5.0);
        c.space.set_altitude(20.0);
        let head_room = Pose::new(Quat::from_rotation_y(-0.4), Vec3::new(0.0, -0.2, 0.0));
        let before = c.space.pose_to_world(&head_room);
        let after_room = Pose::new(Quat::IDENTITY, Vec3::ZERO);
        c.keep_world_over_recentre(&before, &after_room);
        let after = c.space.pose_to_world(&after_room);
        assert_eq!(c.space.altitude, 20.0);
        assert!((after.position - Vec3::new(before.position.x, 21.6, before.position.z)).length() < 1e-5, "{}", after.position);
    }
}
