//! The headset's cameras as seen from the head frame.
//!
//! Only the cameras the calibration marks as head-tracking cameras are used (on the
//! Samsung HMD Odyssey: `HT0` on the left and `HT1` on the right, 640 x 480 each, the
//! same cameras whose controller frames carry the LED images). Their poses and lens
//! models come from the headset's calibration (`codebrix_hmd_core::calibration`, read
//! from the headset and parsed by `codebrix_hmd_wmr::config`); the lens model is
//! [`codebrix_hmd_core::LensModel`]. `codebrix-hmd-tracking`'s `controller_position`
//! builds the rig once from that calibration ([`CameraRig::from_calibration`]); every
//! projection of an LED into an image goes through [`ViewCamera::project`].
//!
//! A camera's frame follows the crate-wide convention: it looks down -Z, +X right, +Y
//! up; pixel x counts to the right and y down.

use glam::{DVec2, DVec3};
use codebrix_hmd_core::{CameraPurpose, HeadsetCalibration, HmdError, HmdResult, LensModel, Pose};

use crate::geometry::Isometry;

/// One head-tracking camera.
#[derive(Debug, Clone)]
pub struct ViewCamera {
    /// Index in [`HeadsetCalibration::cameras`].
    pub calibration_index: usize,
    /// Location name (for example `HT0`).
    pub location: String,
    /// The lens model.
    pub lens: LensModel,
    /// Pose of the camera in the head frame.
    pub head_from_camera: Isometry,
}

impl ViewCamera {
    /// Pixel of a point given in this camera's frame; `None` behind the
    /// camera or outside the lens model.
    pub fn project(&self, point_in_camera: DVec3) -> Option<DVec2> {
        self.lens.project(point_in_camera)
    }

    /// Unit ray (camera frame) through a pixel.
    pub fn unproject(&self, pixel: DVec2) -> Option<DVec3> {
        self.lens.unproject(pixel)
    }

    /// Image size (width, height).
    pub fn image_size(&self) -> [u32; 2] {
        self.lens.image_size()
    }

    /// Whether a pixel lies inside the image with `border` pixels to spare.
    pub fn in_image(&self, pixel: DVec2, border: f64) -> bool {
        let [w, h] = self.image_size();
        pixel.x >= border && pixel.y >= border && pixel.x <= w as f64 - 1.0 - border && pixel.y <= h as f64 - 1.0 - border
    }

    /// Pixels per radian of the lens near `pixel` (from a one-pixel step to the right;
    /// `None` where the lens model cannot unproject either pixel).
    pub fn pixels_per_radian(&self, pixel: DVec2) -> Option<f64> {
        let a = self.unproject(pixel)?;
        let b = self.unproject(pixel + DVec2::new(1.0, 0.0))?;
        let angle = a.angle_between(b);
        (angle > 1e-9).then(|| 1.0 / angle)
    }
}

/// The head-tracking cameras, posed in the head frame.
///
/// The head frame is the one `codebrix-hmd-vio` reports head poses in: halfway
/// between the eyes, as [`codebrix_hmd_core::StereoOptics`] defines it (here: halfway
/// between the calibration's two display poses, with their mean orientation; the
/// calibration's reference frame when there are no displays), so a head
/// pose from the head tracker composes directly with
/// [`ViewCamera::head_from_camera`].
#[derive(Debug, Clone)]
pub struct CameraRig {
    /// The cameras, in calibration order.
    pub cameras: Vec<ViewCamera>,
}

impl CameraRig {
    /// Builds the rig from a headset calibration.
    pub fn from_calibration(calibration: &HeadsetCalibration) -> HmdResult<Self> {
        let head_in_reference = match calibration.displays.as_slice() {
            [a, b, ..] => {
                let reference_to_head = a.pose.inverse().interpolate(&b.pose.inverse(), 0.5);
                reference_to_head.inverse()
            }
            _ => Pose::IDENTITY,
        };
        let head_from_reference = Isometry::from_pose(&head_in_reference).inverse();
        let cameras: Vec<ViewCamera> = calibration
            .cameras
            .iter()
            .enumerate()
            .filter(|(_, c)| c.purpose == CameraPurpose::HeadTracking)
            .map(|(index, c)| ViewCamera {
                calibration_index: index,
                location: c.location.clone(),
                lens: LensModel::of_camera(c),
                head_from_camera: head_from_reference.mul(&Isometry::from_pose(&c.pose)),
            })
            .collect();
        if cameras.is_empty() {
            return Err(HmdError::Calibration("no head-tracking camera".into()));
        }
        Ok(Self { cameras })
    }

    /// The rig position of the camera with a calibration index.
    pub fn position_of(&self, calibration_index: usize) -> Option<usize> {
        self.cameras.iter().position(|c| c.calibration_index == calibration_index)
    }
}
