//! Inertial measurement samples.

use glam::Vec3;

/// Standard gravity in m/s^2.
pub const STANDARD_GRAVITY: f32 = 9.806_65;

/// One calibrated inertial measurement.
///
/// Vectors are in the device's own frame (the headset's, or a controller's for
/// controller samples), using the crate-wide convention (+X right, +Y up, -Z
/// forward; for the headset as seen by the wearer). The driver has applied the
/// device's factory calibration (mixing matrix, bias, rotation into that frame).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImuSample {
    /// Device timestamp in nanoseconds. Only differences between timestamps
    /// are meaningful; the origin is device specific.
    pub timestamp_ns: u64,
    /// Specific force in m/s^2. A headset at rest measures about
    /// [`STANDARD_GRAVITY`] pointing *up*.
    pub accel: Vec3,
    /// Angular velocity in rad/s (right-hand rule about each axis).
    pub gyro: Vec3,
}
