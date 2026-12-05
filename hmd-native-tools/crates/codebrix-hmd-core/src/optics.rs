// The meaning of the WMR "Polynomial3K" display distortion (panel pixel ->
// radially scaled pixel -> inverse affine -> normalised image plane) follows
// Monado (https://gitlab.freedesktop.org/monado/monado), commit
// af5f17c441edfd145ceabe02d36177ecdf19de5f, file
// src/xrt/auxiliary/util/u_distortion_mesh.c (u_compute_distortion_poly_3k,
// u_compute_distortion_bounds_poly_3k; Copyright 2019-2021, Collabora, Ltd.),
// licensed under the Boost Software License 1.0 (BSL-1.0). See
// THIRD-PARTY-NOTICES.txt in the workspace root. The field-of-view bounds here
// are computed differently (over the whole visible area, not along a
// crosshair), and the inverse mapping, head frame and eye poses are not from
// Monado.

//! Lens optics derived from the display calibration: where each panel pixel
//! looks, each eye's field of view and each eye's pose in the head frame.
//!
//! # Conventions
//!
//! * **Panel pixels**: continuous coordinates in the image scanned out to the
//!   headset (for a side-by-side panel, the whole image), origin at the top
//!   left corner of the top left pixel, +x right, +y down. The centre of
//!   pixel `(i, j)` is at `(i + 0.5, j + 0.5)`.
//! * **Tangents**: a viewing direction `(x, y, -1)` in an eye's frame (crate
//!   convention: +X right, +Y up, -Z forward) is described by the tangent
//!   pair `(x, y)`.
//! * **Head frame**: the frame halfway between the two eye frames (orientation
//!   halfway between the eyes' orientations, origin midway between them).
//!   Headset drivers deliver motion samples in this frame's axes (for Windows
//!   Mixed Reality headsets `codebrix_hmd_wmr` rotates them into the "middle of
//!   the eyes" frame, as Monado does), so the orientation tracked from them is
//!   the head frame's orientation.
//! * **Eye texture coordinates** `(u, v)`: `u` from the left edge of an eye's
//!   field of view (0) to the right edge (1), `v` from the top edge (0) to the
//!   bottom edge (1).
//!
//! The only model-specific code is [`DistortionModel::panel_to_ideal`] and its
//! inverse: everything else works for any distortion model.

use glam::{DMat3, DVec2, DVec3, Mat4, Vec4};

use crate::calibration::{DisplayCalibration, DistortionModel, Eye, HeadsetCalibration};
use crate::error::{HmdError, HmdResult};
use crate::pose::Pose;

/// How much the field of view is widened beyond the exact bounds of the
/// visible area, in tangent units, so that interpolation and rounding never
/// sample outside the rendered image (chosen: about 0.3 degrees near the axis;
/// not derived from a measurement).
const FOV_MARGIN: f64 = 0.005;

/// A field of view with independent angles on each side (radians).
///
/// As in OpenXR, `angle_left` and `angle_down` are normally negative and
/// `angle_right` and `angle_up` positive.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fov {
    /// Angle of the left edge (negative is left of the forward axis).
    pub angle_left: f32,
    /// Angle of the right edge.
    pub angle_right: f32,
    /// Angle of the top edge.
    pub angle_up: f32,
    /// Angle of the bottom edge (negative is below the forward axis).
    pub angle_down: f32,
}

impl Fov {
    /// Builds a field of view from the tangents of its edges.
    pub fn from_tangents(left: f64, right: f64, up: f64, down: f64) -> Self {
        Self {
            angle_left: left.atan() as f32,
            angle_right: right.atan() as f32,
            angle_up: up.atan() as f32,
            angle_down: down.atan() as f32,
        }
    }

    /// The tangents of the edges: `[left, right, up, down]`.
    pub fn tangents(&self) -> [f64; 4] {
        [
            f64::from(self.angle_left).tan(),
            f64::from(self.angle_right).tan(),
            f64::from(self.angle_up).tan(),
            f64::from(self.angle_down).tan(),
        ]
    }

    /// Full horizontal angle in degrees.
    pub fn horizontal_degrees(&self) -> f32 {
        (self.angle_right - self.angle_left).to_degrees()
    }

    /// Full vertical angle in degrees.
    pub fn vertical_degrees(&self) -> f32 {
        (self.angle_up - self.angle_down).to_degrees()
    }

    /// Eye texture coordinates of a viewing direction given as tangents.
    pub fn tangent_to_uv(&self, tangent: DVec2) -> DVec2 {
        let [l, r, u, d] = self.tangents();
        DVec2::new((tangent.x - l) / (r - l), (u - tangent.y) / (u - d))
    }

    /// Viewing direction (as tangents) of eye texture coordinates.
    pub fn uv_to_tangent(&self, uv: DVec2) -> DVec2 {
        let [l, r, u, d] = self.tangents();
        DVec2::new(l + uv.x * (r - l), u - uv.y * (u - d))
    }

    /// Right-handed perspective projection for this field of view, looking
    /// down -Z, with depth mapped to 0 (at `near`) .. 1 (at `far`) as wgpu
    /// and Vulkan expect.
    pub fn projection(&self, near: f32, far: f32) -> Mat4 {
        let [l, r, u, d] = self.tangents().map(|t| t as f32);
        let (w, h) = (r - l, u - d);
        Mat4::from_cols(
            Vec4::new(2.0 / w, 0.0, 0.0, 0.0),
            Vec4::new(0.0, 2.0 / h, 0.0, 0.0),
            Vec4::new((r + l) / w, (u + d) / h, far / (near - far), -1.0),
            Vec4::new(0.0, 0.0, near * far / (near - far), 0.0),
        )
    }
}

/// The view matrix (world to eye) of an eye whose pose in the world is given.
pub fn view_matrix(eye_in_world: &Pose) -> Mat4 {
    let inverse = eye_in_world.inverse();
    Mat4::from_rotation_translation(inverse.orientation, inverse.position)
}

/// A rectangle of the panel image, in whole pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PanelRect {
    /// Left edge.
    pub x: u32,
    /// Top edge.
    pub y: u32,
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
}

/// How a panel turns a frame into light.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelScanout {
    /// The whole panel lights up at once (or the timing is unknown).
    Global,
    /// Rows light up one after another from the top of the image to the
    /// bottom, while the image is scanned out.
    RollingTopToBottom,
}

impl DistortionModel {
    /// Maps a panel pixel to the point of an ideal (distortion-free) display
    /// that the eye sees through the lens at that pixel. The calibration's
    /// inverse affine transform then takes the ideal point to the viewing
    /// direction.
    pub fn panel_to_ideal(&self, panel: DVec2) -> DVec2 {
        match *self {
            DistortionModel::Polynomial3K { center, k } => {
                let c = center.as_dvec2();
                let p = panel - c;
                let r2 = p.length_squared();
                c + p * (1.0 + r2 * (k[0] + r2 * (k[1] + r2 * k[2])))
            }
        }
    }

    /// The inverse of [`panel_to_ideal`](Self::panel_to_ideal), found
    /// numerically. `None` if it does not converge (outside the range where
    /// the model is invertible).
    pub fn ideal_to_panel(&self, ideal: DVec2) -> Option<DVec2> {
        match *self {
            DistortionModel::Polynomial3K { center, k } => {
                let c = center.as_dvec2();
                let q = ideal - c;
                let s = q.length();
                if s == 0.0 {
                    return Some(c);
                }
                // Solve r * (1 + k1 r^2 + k2 r^4 + k3 r^6) = s for r.
                let mut r = s;
                for _ in 0..50 {
                    let r2 = r * r;
                    let f = r * (1.0 + r2 * (k[0] + r2 * (k[1] + r2 * k[2]))) - s;
                    let df = 1.0 + r2 * (3.0 * k[0] + r2 * (5.0 * k[1] + r2 * 7.0 * k[2]));
                    if df <= 0.0 || !df.is_finite() {
                        return None;
                    }
                    let step = f / df;
                    r -= step;
                    if step.abs() < 1e-9 {
                        return (r >= 0.0).then(|| c + q * (r / s));
                    }
                }
                None
            }
        }
    }

    /// Derivative of the radial scaling: how many ideal-display pixels one
    /// panel pixel spans, radially, at distance `radius` (panel pixels) from
    /// the distortion centre. Positive everywhere the model is invertible.
    pub fn radial_derivative(&self, radius: f64) -> f64 {
        match *self {
            DistortionModel::Polynomial3K { k, .. } => {
                let r2 = radius * radius;
                1.0 + r2 * (3.0 * k[0] + r2 * (5.0 * k[1] + r2 * 7.0 * k[2]))
            }
        }
    }

    /// The distortion centre in panel pixels.
    pub fn center(&self) -> DVec2 {
        match *self {
            DistortionModel::Polynomial3K { center, .. } => center.as_dvec2(),
        }
    }
}

/// Everything needed to draw one eye's image onto the panel.
#[derive(Debug, Clone, PartialEq)]
pub struct EyeOptics {
    /// Which eye.
    pub eye: Eye,
    /// The part of the panel image this eye sees.
    pub viewport: PanelRect,
    /// Where the calibration's pixel origin lies in the panel image (zero
    /// when the calibration already uses whole-panel coordinates).
    pub calibration_origin: DVec2,
    /// Centre of the visible area, in panel pixels.
    pub visible_center: DVec2,
    /// Radius of the visible area, in panel pixels.
    pub visible_radius: f64,
    /// Lens distortion for red, green and blue (in calibration coordinates).
    pub distortion: [DistortionModel; 3],
    /// Maps an ideal-display point `(x, y, 1)` (calibration coordinates) to
    /// the viewing direction in the eye frame, scaled so that its z is -1
    /// (crate axes). Derived from the calibration's inverse affine transform.
    pub ideal_to_direction: DMat3,
    /// The field of view the eye image must cover: every visible panel pixel
    /// of every colour channel looks inside it.
    pub fov: Fov,
    /// Pose of the eye in the head frame.
    pub pose_in_head: Pose,
}

impl EyeOptics {
    /// Builds one eye's optics. `viewport` and `calibration_origin` place the
    /// calibration's pixel coordinates in the panel image; `pose_in_head` is
    /// the eye's pose in the head frame.
    pub fn new(
        display: &DisplayCalibration,
        viewport: PanelRect,
        calibration_origin: DVec2,
        pose_in_head: Pose,
    ) -> HmdResult<Self> {
        let affine = display.affine.as_dmat3();
        if affine.determinant().abs() < 1e-9 {
            return Err(HmdError::Calibration(format!(
                "{:?} eye: the affine transform cannot be inverted",
                display.eye
            )));
        }
        // The calibration's normalised image plane uses +Y down and +Z
        // forward; flip Y and Z to get crate axes with z = -1.
        let flip = DMat3::from_diagonal(DVec3::new(1.0, -1.0, -1.0));
        let mut optics = Self {
            eye: display.eye,
            viewport,
            calibration_origin,
            visible_center: display.visible_center.as_dvec2() + calibration_origin,
            visible_radius: f64::from(display.visible_radius),
            distortion: display.distortion,
            ideal_to_direction: flip * affine.inverse(),
            fov: Fov::from_tangents(-1.0, 1.0, 1.0, -1.0),
            pose_in_head,
        };
        let points = optics.visible_boundary();
        if points.is_empty() {
            return Err(HmdError::Calibration(format!(
                "{:?} eye: the visible area does not overlap the eye's part of the panel",
                display.eye
            )));
        }
        let (mut min, mut max) = (DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY));
        for channel in 0..3 {
            for &p in &points {
                let t = optics.panel_to_tangent(channel, p);
                min = min.min(t);
                max = max.max(t);
            }
        }
        if !(min.is_finite() && max.is_finite() && min.x < 0.0 && max.x > 0.0 && min.y < 0.0 && max.y > 0.0) {
            return Err(HmdError::Calibration(format!(
                "{:?} eye: the visible area does not surround the optical axis (tangents {min} .. {max})",
                display.eye
            )));
        }
        optics.fov = Fov::from_tangents(
            min.x - FOV_MARGIN,
            max.x + FOV_MARGIN,
            max.y + FOV_MARGIN,
            min.y - FOV_MARGIN,
        );
        Ok(optics)
    }

    /// Whether a panel point lies in this eye's visible area (inside both
    /// the viewport and the visible circle).
    pub fn is_visible(&self, panel: DVec2) -> bool {
        let v = self.viewport;
        panel.x >= f64::from(v.x)
            && panel.x <= f64::from(v.x + v.width)
            && panel.y >= f64::from(v.y)
            && panel.y <= f64::from(v.y + v.height)
            && panel.distance_squared(self.visible_center) <= self.visible_radius * self.visible_radius
    }

    /// Points on the boundary of the visible area (viewport clipped by the
    /// visible circle), every half pixel. Extremes of any viewing-direction
    /// coordinate over the visible area lie on this boundary, because the
    /// lens mapping is continuous and invertible there.
    pub fn visible_boundary(&self) -> Vec<DVec2> {
        let v = self.viewport;
        let (x0, x1) = (f64::from(v.x), f64::from(v.x + v.width));
        let (y0, y1) = (f64::from(v.y), f64::from(v.y + v.height));
        let (c, radius) = (self.visible_center, self.visible_radius);
        let mut points = Vec::new();
        let mut y = y0;
        while y <= y1 {
            let dy = y - c.y;
            if dy.abs() <= radius {
                let half = (radius * radius - dy * dy).sqrt();
                let (a, b) = (x0.max(c.x - half), x1.min(c.x + half));
                if a <= b {
                    points.push(DVec2::new(a, y));
                    points.push(DVec2::new(b, y));
                }
            }
            y += 0.5;
        }
        let mut x = x0;
        while x <= x1 {
            let dx = x - c.x;
            if dx.abs() <= radius {
                let half = (radius * radius - dx * dx).sqrt();
                let (a, b) = (y0.max(c.y - half), y1.min(c.y + half));
                if a <= b {
                    points.push(DVec2::new(x, a));
                    points.push(DVec2::new(x, b));
                }
            }
            x += 0.5;
        }
        points
    }

    /// Viewing direction (tangents, crate axes) that colour `channel`
    /// (0 red, 1 green, 2 blue) of a panel point shows.
    pub fn panel_to_tangent(&self, channel: usize, panel: DVec2) -> DVec2 {
        let ideal = self.distortion[channel].panel_to_ideal(panel - self.calibration_origin);
        let d = self.ideal_to_direction * ideal.extend(1.0);
        DVec2::new(d.x / -d.z, d.y / -d.z)
    }

    /// The panel point whose colour `channel` shows the viewing direction
    /// given as tangents, if the lens model can be inverted there.
    pub fn tangent_to_panel(&self, channel: usize, tangent: DVec2) -> Option<DVec2> {
        let direction_to_ideal = self.ideal_to_direction.inverse();
        let h = direction_to_ideal * DVec3::new(tangent.x, tangent.y, -1.0);
        if h.z.abs() < 1e-12 {
            return None;
        }
        let ideal = DVec2::new(h.x / h.z, h.y / h.z);
        self.distortion[channel]
            .ideal_to_panel(ideal)
            .map(|p| p + self.calibration_origin)
    }

    /// Eye texture coordinates that colour `channel` of a panel point samples.
    pub fn panel_to_uv(&self, channel: usize, panel: DVec2) -> DVec2 {
        self.fov.tangent_to_uv(self.panel_to_tangent(channel, panel))
    }

    /// Panel pixels per tangent unit at the lens centre (green channel),
    /// horizontally and vertically: the panel's own sampling density there.
    pub fn center_pixels_per_tangent(&self) -> DVec2 {
        let center = self.distortion[1].center() + self.calibration_origin;
        let h = 0.5;
        let dx = self.panel_to_tangent(1, center + DVec2::new(h, 0.0)) - self.panel_to_tangent(1, center - DVec2::new(h, 0.0));
        let dy = self.panel_to_tangent(1, center + DVec2::new(0.0, h)) - self.panel_to_tangent(1, center - DVec2::new(0.0, h));
        DVec2::new(1.0 / dx.length(), 1.0 / dy.length())
    }
}

/// The optics of both eyes and how they sit in the head frame.
#[derive(Debug, Clone, PartialEq)]
pub struct StereoOptics {
    /// Size of the panel image (both eyes), in pixels.
    pub panel_size: [u32; 2],
    /// Left eye, then right eye.
    pub eyes: [EyeOptics; 2],
    /// Pose of the head frame in the calibration's reference frame.
    pub head_in_reference: Pose,
}

impl StereoOptics {
    /// Derives the optics from the factory calibration.
    ///
    /// When both displays report the same size and the right eye's visible
    /// area lies in the right half of it, the calibration describes one
    /// side-by-side panel in whole-panel coordinates (as Windows Mixed
    /// Reality headsets do): each eye gets its half. Otherwise each display
    /// is a panel of its own, and the two are placed side by side (left
    /// first) in one panel image.
    pub fn from_calibration(calibration: &HeadsetCalibration) -> HmdResult<Self> {
        let missing = |eye| HmdError::Calibration(format!("no display calibration for the {eye:?} eye"));
        let left = calibration.display(Eye::Left).ok_or_else(|| missing(Eye::Left))?;
        let right = calibration.display(Eye::Right).ok_or_else(|| missing(Eye::Right))?;
        let [lw, lh] = left.display_size;
        let [rw, rh] = right.display_size;
        if lw == 0 || lh == 0 || rw == 0 || rh == 0 {
            return Err(HmdError::Calibration("a display reports a zero size".into()));
        }
        let shared = left.display_size == right.display_size && right.visible_center.x > lw as f32 / 2.0;
        let (panel_size, viewports, origins) = if shared {
            let half = lw / 2;
            (
                [lw, lh],
                [
                    PanelRect { x: 0, y: 0, width: half, height: lh },
                    PanelRect { x: half, y: 0, width: lw - half, height: lh },
                ],
                [DVec2::ZERO, DVec2::ZERO],
            )
        } else {
            (
                [lw + rw, lh.max(rh)],
                [
                    PanelRect { x: 0, y: 0, width: lw, height: lh },
                    PanelRect { x: lw, y: 0, width: rw, height: rh },
                ],
                [DVec2::ZERO, DVec2::new(f64::from(lw), 0.0)],
            )
        };

        // The head frame lies halfway between the eyes. Interpolating the
        // inverse poses (reference -> eye) matches how drivers that store
        // eye extrinsics that way define "the middle of the eyes".
        let reference_to_head = left.pose.inverse().interpolate(&right.pose.inverse(), 0.5);
        let head_in_reference = reference_to_head.inverse();
        let eyes = [
            EyeOptics::new(left, viewports[0], origins[0], reference_to_head.mul_pose(&left.pose))?,
            EyeOptics::new(right, viewports[1], origins[1], reference_to_head.mul_pose(&right.pose))?,
        ];
        Ok(Self { panel_size, eyes, head_in_reference })
    }

    /// One eye's optics.
    pub fn eye(&self, eye: Eye) -> &EyeOptics {
        &self.eyes[eye.index()]
    }

    /// Distance between the two eye positions, in metres (as calibrated).
    pub fn eye_separation(&self) -> f32 {
        self.eyes[0].pose_in_head.position.distance(self.eyes[1].pose_in_head.position)
    }

    /// The two eyes' poses in the head frame (left, then right) for a viewer
    /// whose eyes are `eye_separation` metres apart instead of the calibrated
    /// [`eye_separation`](Self::eye_separation): each eye moves by half the
    /// difference along the line joining the two calibrated eye positions,
    /// so the midpoint and both orientations stay as calibrated.
    ///
    /// Use these for the view transforms. Nothing else changes: the field
    /// of view, the lens mapping and the projection stay as calibrated (on a
    /// headset whose lenses move with their own screens each eye's optics do
    /// not change with the lens setting; that the Samsung HMD Odyssey is such a
    /// headset is an ASSUMPTION, supported only by its calibration holding one
    /// fixed lens model per eye whatever the dial reads, not measured).
    pub fn eye_poses_with_separation(&self, eye_separation: f32) -> [Pose; 2] {
        let [left, right] = [self.eyes[0].pose_in_head, self.eyes[1].pose_in_head];
        let axis = (right.position - left.position).try_normalize().unwrap_or(glam::Vec3::X);
        let shift = axis * ((eye_separation - self.eye_separation()) / 2.0);
        [
            Pose::new(left.orientation, left.position - shift),
            Pose::new(right.orientation, right.position + shift),
        ]
    }

    /// Angle between the two eyes' orientations, in degrees.
    pub fn eye_relative_rotation_degrees(&self) -> f32 {
        self.eyes[0]
            .pose_in_head
            .orientation
            .angle_between(self.eyes[1].pose_in_head.orientation)
            .to_degrees()
    }

    /// Horizontal field of view of both eyes together, in degrees: from the
    /// left eye's left edge to the right eye's right edge, measured in the
    /// head frame (ignoring the small rotations of the eyes).
    pub fn combined_horizontal_degrees(&self) -> f32 {
        (self.eyes[1].fov.angle_right - self.eyes[0].fov.angle_left).to_degrees()
    }
}

#[cfg(test)]
mod tests {
    //! The calibration values below are this development headset's own
    //! (Samsung HMD Odyssey), copied from its decoded configuration (the test
    //! fixture crates/codebrix-hmd-wmr/tests/fixtures/odyssey-headset-calibration.json). The eye poses
    //! are not needed for these tests; codebrix-hmd-wmr's integration tests check the
    //! poses parsed from the same file.

    use super::*;
    use glam::{Mat3, Quat, Vec2, Vec3};

    fn poly(center: [f64; 2], k: [f64; 3]) -> DistortionModel {
        DistortionModel::Polynomial3K { center: Vec2::new(center[0] as f32, center[1] as f32), k }
    }

    fn odyssey_display(eye: Eye) -> DisplayCalibration {
        let (affine, center, distortion, x) = match eye {
            Eye::Left => (
                [907.5106201171875, 0.2892332077026367, 784.9448852539062, 0.0, 907.2579956054688, 796.5767211914062],
                [784.9448556390317, 796.5767407718791],
                [
                    poly([788.0996552857117, 794.8487472643448], [4.3028069160536495e-07, 1.5215423277540966e-13, 6.918991483785392e-19]),
                    poly([788.3367040253202, 793.4622987180464], [4.5233992197566905e-07, 7.570510275131184e-14, 8.753835796665701e-19]),
                    poly([788.7242547177735, 795.4593165507797], [5.216741812881628e-07, -1.878892886807959e-13, 1.3272730324490258e-18]),
                ],
                -0.033,
            ),
            Eye::Right => (
                [906.1627807617188, -0.12767326831817627, 2093.683349609375, 0.0, 906.0455322265625, 810.4805908203125],
                [2093.6832489978037, 810.4805740837046],
                [
                    poly([2093.8977848362524, 811.0719211221635], [4.091890859280147e-07, 2.1741831557002685e-13, 6.046083139189282e-19]),
                    poly([2094.3832521739437, 809.4015970277591], [4.3590803959885385e-07, 1.2816038436156506e-13, 7.995131168662116e-19]),
                    poly([2095.3217052130626, 811.0430742810831], [5.122940319412173e-07, -1.5674879234036062e-13, 1.2758483756829968e-18]),
                ],
                0.033,
            ),
        };
        let a = affine.map(|v| v as f32);
        DisplayCalibration {
            eye,
            display_size: [2880, 1600],
            visible_center: Vec2::new(center[0] as f32, center[1] as f32),
            visible_radius: 820.0,
            affine: Mat3::from_cols_array(&[a[0], a[1], a[2], a[3], a[4], a[5], 0.0, 0.0, 1.0]).transpose(),
            distortion,
            pose: Pose::new(Quat::IDENTITY, Vec3::new(x, 0.0, 0.0)),
            stated_fov: None,
            stated_vblank_to_photon_latency: None,
        }
    }

    fn odyssey() -> StereoOptics {
        let calibration = HeadsetCalibration {
            identity: Default::default(),
            displays: vec![odyssey_display(Eye::Left), odyssey_display(Eye::Right)],
            inertial_sensors: vec![],
            cameras: vec![],
        };
        StereoOptics::from_calibration(&calibration).unwrap()
    }

    fn principal_point(eye: &EyeOptics) -> DVec2 {
        // The ideal point that looks straight ahead.
        let h = eye.ideal_to_direction.inverse() * DVec3::new(0.0, 0.0, -1.0);
        DVec2::new(h.x / h.z, h.y / h.z)
    }

    #[test]
    fn panel_is_split_into_halves() {
        let optics = odyssey();
        assert_eq!(optics.panel_size, [2880, 1600]);
        assert_eq!(optics.eyes[0].viewport, PanelRect { x: 0, y: 0, width: 1440, height: 1600 });
        assert_eq!(optics.eyes[1].viewport, PanelRect { x: 1440, y: 0, width: 1440, height: 1600 });
    }

    #[test]
    fn lens_centre_looks_along_the_optical_axis() {
        let optics = odyssey();
        for eye in &optics.eyes {
            let p = principal_point(eye);
            for channel in 0..3 {
                // The distortion centres lie within 5 px of the principal point
                // (0.6 to 4.6 px on this headset), where the lens hardly bends:
                // the pixel there looks within 0.01 degrees of straight ahead.
                let t = eye.panel_to_tangent(channel, p);
                assert!(t.length() < 1.75e-4, "{:?} channel {channel}: {t}", eye.eye);
            }
        }
    }

    #[test]
    fn radial_mapping_is_monotonic_beyond_the_visible_area() {
        let optics = odyssey();
        for eye in &optics.eyes {
            for model in &eye.distortion {
                let mut last = 0.0;
                for step in 1..=1200 {
                    let r = f64::from(step);
                    assert!(model.radial_derivative(r) > 1.0, "r = {r}");
                    let ideal = model.panel_to_ideal(model.center() + DVec2::new(r, 0.0));
                    let s = (ideal - model.center()).length();
                    assert!(s > last && s >= r);
                    last = s;
                }
            }
        }
    }

    #[test]
    fn tangents_increase_along_rows_and_columns() {
        let optics = odyssey();
        for eye in &optics.eyes {
            let c = eye.visible_center;
            for channel in 0..3 {
                let mut last = f64::NEG_INFINITY;
                for x in eye.viewport.x..eye.viewport.x + eye.viewport.width {
                    let t = eye.panel_to_tangent(channel, DVec2::new(f64::from(x) + 0.5, c.y));
                    assert!(t.x > last);
                    last = t.x;
                }
                // Panel +y is down; tangent +y is up.
                let mut last = f64::INFINITY;
                for y in 0..1600 {
                    let t = eye.panel_to_tangent(channel, DVec2::new(c.x, f64::from(y) + 0.5));
                    assert!(t.y < last);
                    last = t.y;
                }
            }
        }
    }

    #[test]
    fn mapping_is_point_symmetric_about_the_distortion_centre() {
        let optics = odyssey();
        for eye in &optics.eyes {
            for channel in 0..3 {
                let c = eye.distortion[channel].center();
                let tc = eye.panel_to_tangent(channel, c);
                for offset in [DVec2::new(600.0, 0.0), DVec2::new(0.0, 700.0), DVec2::new(400.0, -450.0)] {
                    let a = eye.panel_to_tangent(channel, c + offset);
                    let b = eye.panel_to_tangent(channel, c - offset);
                    assert!((a + b - 2.0 * tc).length() < 1e-9, "{a} {b} {tc}");
                }
            }
        }
    }

    #[test]
    fn inverse_mapping_round_trips() {
        let optics = odyssey();
        for eye in &optics.eyes {
            for channel in 0..3 {
                for (x, y) in [(10.0, 800.0), (700.0, 20.0), (1430.0, 1590.0), (720.0, 800.0)] {
                    let p = DVec2::new(f64::from(eye.viewport.x) + x, y);
                    let t = eye.panel_to_tangent(channel, p);
                    let back = eye.tangent_to_panel(channel, t).unwrap();
                    assert!((back - p).length() < 1e-6, "{p} -> {t} -> {back}");
                }
            }
        }
    }

    #[test]
    fn field_of_view_is_plausible_and_mirrored_between_the_eyes() {
        let optics = odyssey();
        let (l, r) = (&optics.eyes[0].fov, &optics.eyes[1].fov);
        for fov in [l, r] {
            assert!((100.0..112.0).contains(&fov.horizontal_degrees()), "{fov:?}");
            assert!((105.0..118.0).contains(&fov.vertical_degrees()), "{fov:?}");
        }
        // Temporal sides (left of the left eye, right of the right eye) are
        // wider than the nasal sides, and the eyes mirror each other.
        assert!(-l.angle_left > l.angle_right + 0.05);
        assert!(r.angle_right > -r.angle_left + 0.05);
        assert!((-l.angle_left - r.angle_right).abs().to_degrees() < 1.5);
        assert!((l.angle_right + r.angle_left).abs().to_degrees() < 1.5);
        let combined = optics.combined_horizontal_degrees();
        assert!((105.0..118.0).contains(&combined), "{combined}");
    }

    #[test]
    fn every_visible_pixel_samples_inside_the_eye_image() {
        let optics = odyssey();
        for eye in &optics.eyes {
            let v = eye.viewport;
            for y in (0..v.height).step_by(7) {
                for x in (0..v.width).step_by(7) {
                    let p = DVec2::new(f64::from(v.x + x) + 0.5, f64::from(y) + 0.5);
                    if !eye.is_visible(p) {
                        continue;
                    }
                    for channel in 0..3 {
                        let uv = eye.panel_to_uv(channel, p);
                        assert!(uv.cmpge(DVec2::ZERO).all() && uv.cmple(DVec2::ONE).all(), "{p}: {uv}");
                    }
                }
            }
        }
    }

    #[test]
    fn colour_channels_separate_towards_the_edge() {
        let optics = odyssey();
        let eye = &optics.eyes[0];
        let c = eye.distortion[1].center();
        let spread = |r: f64| {
            let t: Vec<f64> = (0..3).map(|ch| eye.panel_to_tangent(ch, c + DVec2::new(-r, 0.0)).x).collect();
            (t[0], t[1], t[2])
        };
        let (red, green, blue) = spread(780.0);
        // The lens bends blue most: at the edge the blue channel must sample
        // further out than green, and green further than red.
        assert!(blue < green && green < red, "{red} {green} {blue}");
        let (r0, _, b0) = spread(50.0);
        assert!((r0 - b0).abs() < (red - blue).abs() / 20.0);
    }

    #[test]
    fn eyes_move_sideways_by_half_the_separation_change() {
        let mut optics = odyssey();
        // Give the eyes a small toe-in and an offset, as real calibrations have.
        optics.eyes[0].pose_in_head = Pose::new(Quat::from_rotation_y(0.01), Vec3::new(-0.033, 0.001, 0.002));
        optics.eyes[1].pose_in_head = Pose::new(Quat::from_rotation_y(-0.01), Vec3::new(0.033, -0.001, 0.002));
        let calibrated = optics.eye_separation();
        // The calibrated separation gives the calibrated poses back.
        let same = optics.eye_poses_with_separation(calibrated);
        for i in 0..2 {
            assert!((same[i].position - optics.eyes[i].pose_in_head.position).length() < 1e-7);
        }
        for separation in [0.058_f32, 0.0607, 0.0716, 0.080] {
            let [left, right] = optics.eye_poses_with_separation(separation);
            assert!((left.position.distance(right.position) - separation).abs() < 1e-6, "{separation}");
            // Midpoint and orientations unchanged.
            let mid = (left.position + right.position) / 2.0;
            assert!((mid - Vec3::new(0.0, 0.0, 0.002)).length() < 1e-7);
            assert_eq!(left.orientation, optics.eyes[0].pose_in_head.orientation);
            assert_eq!(right.orientation, optics.eyes[1].pose_in_head.orientation);
            // Each eye moved by half the change, along the line between the eyes.
            let half = (separation - calibrated) / 2.0;
            let moved = left.position - optics.eyes[0].pose_in_head.position;
            let axis = (optics.eyes[1].pose_in_head.position - optics.eyes[0].pose_in_head.position).normalize();
            assert!((moved + axis * half).length() < 1e-7, "{moved}");
        }
        // 58 mm instead of 66 mm: each eye 4 mm closer to the middle.
        let [left, _] = optics.eye_poses_with_separation(0.058);
        assert!((left.position.x - (-0.029)).abs() < 5e-5, "{}", left.position.x);
    }

    #[test]
    fn projection_maps_fov_edges_to_clip_edges() {
        let fov = Fov::from_tangents(-1.4, 1.2, 1.5, -1.3);
        let m = fov.projection(0.1, 100.0);
        let ndc = |x: f32, y: f32, z: f32| {
            let c = m * Vec4::new(x, y, z, 1.0);
            c.truncate() / c.w
        };
        assert!((ndc(-1.4 * 2.0, 0.0, -2.0).x + 1.0).abs() < 1e-5);
        assert!((ndc(1.2 * 2.0, 0.0, -2.0).x - 1.0).abs() < 1e-5);
        assert!((ndc(0.0, 1.5 * 3.0, -3.0).y - 1.0).abs() < 1e-5);
        assert!((ndc(0.0, -1.3 * 3.0, -3.0).y + 1.0).abs() < 1e-5);
        assert!(ndc(0.0, 0.0, -0.1).z.abs() < 1e-5);
        assert!((ndc(0.0, 0.0, -100.0).z - 1.0).abs() < 1e-5);
        let uv = fov.tangent_to_uv(DVec2::new(-1.4, 1.5));
        assert!(uv.length() < 1e-6);
        let t = fov.uv_to_tangent(DVec2::new(1.0, 1.0));
        assert!((t - DVec2::new(1.2, -1.3)).length() < 1e-6);
    }
}
