//! Grey-scale images from a headset's tracking cameras.

use std::fmt;
use std::sync::Arc;

/// What a camera frame was exposed for.
///
/// Headsets that track hand controllers by their LEDs interleave short
/// exposures (only the LEDs are bright) with normal exposures of the room. On
/// the Samsung HMD Odyssey at 90 frames per second the cameras repeat one room
/// frame and two controller frames (measured; the controller frames have their
/// own exposure and gain, set with camera ids 2 and 3). How a driver tells
/// them apart is the driver's business (`codebrix_hmd_wmr::camera`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CameraFrameKind {
    /// Normal exposure: a view of the room, for head tracking.
    RoomTracking,
    /// Very short exposure: dark except for bright light sources such as
    /// controller LEDs.
    ControllerTracking,
}

/// One 8-bit grey-scale image from one camera.
///
/// The pixels live in a buffer that may be shared with the images of the
/// other cameras captured at the same moment (headsets often deliver all
/// cameras side by side in one buffer), so cloning a frame is cheap and
/// splitting a combined buffer copies nothing.
#[derive(Clone)]
pub struct CameraFrame {
    /// Index of the camera in [`HeadsetCalibration::cameras`](crate::HeadsetCalibration::cameras).
    pub camera: usize,
    /// What the frame was exposed for.
    pub kind: CameraFrameKind,
    /// Frame counter, counting every frame the device produced (gaps mean
    /// frames were lost). Frames of all cameras captured together share it.
    pub sequence: u64,
    /// `CLOCK_MONOTONIC` time in nanoseconds at which the host received the
    /// start of the frame (for the Odyssey's cameras: the V4L2 buffer timestamp,
    /// taken when the frame's first USB payload arrives; see
    /// `codebrix_hmd_wmr::camera`).
    pub host_arrival_ns: u64,
    /// The driver's estimate of the middle of the exposure, on the same
    /// clock as [`host_arrival_ns`](Self::host_arrival_ns). How good the
    /// estimate is depends on the driver (see its documentation); use
    /// [`ClockEstimator`](crate::ClockEstimator) to put it on the motion
    /// sensor's clock.
    pub host_exposure_midpoint_ns: u64,
    /// The middle of the exposure on the motion sensor's clock (the clock of
    /// [`ImuSample::timestamp_ns`](crate::ImuSample::timestamp_ns)), in
    /// nanoseconds, once whoever relates the two clocks has filled it in;
    /// `None` until then.
    pub sensor_exposure_midpoint_ns: Option<u64>,
    /// Exposure time in microseconds.
    pub exposure_us: f32,
    /// Analogue gain as reported by the device, in device-specific units.
    pub gain: u32,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    data: Arc<[u8]>,
    offset: usize,
    stride: usize,
}

impl CameraFrame {
    /// Describes an image of `width` x `height` pixels stored in `data`,
    /// starting at byte `offset`, with rows `stride` bytes apart. All other
    /// fields start out as zero / room tracking; set them after creating the
    /// frame.
    ///
    /// # Panics
    ///
    /// If the image does not fit in `data`, or `stride` is smaller than
    /// `width`.
    pub fn new(data: Arc<[u8]>, offset: usize, stride: usize, width: u32, height: u32) -> Self {
        assert!(stride >= width as usize, "stride smaller than the width");
        if height > 0 {
            let end = offset + stride * (height as usize - 1) + width as usize;
            assert!(end <= data.len(), "image does not fit in the buffer");
        }
        Self {
            camera: 0,
            kind: CameraFrameKind::RoomTracking,
            sequence: 0,
            host_arrival_ns: 0,
            host_exposure_midpoint_ns: 0,
            sensor_exposure_midpoint_ns: None,
            exposure_us: 0.0,
            gain: 0,
            width,
            height,
            data,
            offset,
            stride,
        }
    }

    /// One row of pixels (`y` from 0 at the top).
    ///
    /// # Panics
    ///
    /// If `y` is not less than the height.
    pub fn row(&self, y: u32) -> &[u8] {
        assert!(y < self.height, "row {y} out of range");
        let start = self.offset + y as usize * self.stride;
        &self.data[start..start + self.width as usize]
    }

    /// All rows, top to bottom.
    pub fn rows(&self) -> impl Iterator<Item = &[u8]> + '_ {
        (0..self.height).map(|y| self.row(y))
    }

    /// The pixel at column `x`, row `y`.
    pub fn pixel(&self, x: u32, y: u32) -> u8 {
        self.row(y)[x as usize]
    }

    /// The pixels as one contiguous buffer, row by row (copies).
    pub fn to_vec(&self) -> Vec<u8> {
        let mut pixels = Vec::with_capacity(self.width as usize * self.height as usize);
        for row in self.rows() {
            pixels.extend_from_slice(row);
        }
        pixels
    }

    /// Mean pixel value (0 to 255).
    pub fn mean_brightness(&self) -> f64 {
        let count = self.width as u64 * self.height as u64;
        if count == 0 {
            return 0.0;
        }
        let sum: u64 = self
            .rows()
            .map(|row| row.iter().map(|&p| p as u64).sum::<u64>())
            .sum();
        sum as f64 / count as f64
    }

    /// The whole buffer the pixels live in (possibly shared with the images
    /// of other cameras and holding more than this image, such as a row of
    /// device metadata).
    pub fn buffer(&self) -> &Arc<[u8]> {
        &self.data
    }

    /// Byte offset of the top-left pixel in [`buffer`](Self::buffer).
    pub fn buffer_offset(&self) -> usize {
        self.offset
    }

    /// Distance in bytes between the starts of two rows in
    /// [`buffer`](Self::buffer).
    pub fn stride(&self) -> usize {
        self.stride
    }

    /// Brightness statistics of every `step`-th pixel of every `step`-th row (`step` 1:
    /// every pixel).
    ///
    /// # Panics
    ///
    /// If `step` is zero.
    pub fn statistics(&self, step: u32) -> ImageStatistics {
        assert!(step > 0, "step must be at least 1");
        let mut histogram = [0u64; 256];
        for y in (0..self.height).step_by(step as usize) {
            for &p in self.row(y).iter().step_by(step as usize) {
                histogram[p as usize] += 1;
            }
        }
        ImageStatistics { histogram }
    }
}

/// Brightness statistics of an image (or of a sample of its pixels), kept
/// as a histogram of the 256 grey levels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageStatistics {
    /// Number of pixels at each grey level.
    pub histogram: [u64; 256],
}

impl Default for ImageStatistics {
    fn default() -> Self {
        Self {
            histogram: [0; 256],
        }
    }
}

impl ImageStatistics {
    /// Adds the pixels of another histogram.
    pub fn merge(&mut self, other: &ImageStatistics) {
        for (a, b) in self.histogram.iter_mut().zip(&other.histogram) {
            *a += b;
        }
    }

    /// Number of pixels counted.
    pub fn pixels(&self) -> u64 {
        self.histogram.iter().sum()
    }

    /// Mean grey level (0 for an empty histogram).
    pub fn mean(&self) -> f64 {
        let n = self.pixels();
        if n == 0 {
            return 0.0;
        }
        let sum: u64 = self
            .histogram
            .iter()
            .enumerate()
            .map(|(level, &count)| level as u64 * count)
            .sum();
        sum as f64 / n as f64
    }

    /// Standard deviation of the grey levels.
    pub fn std_dev(&self) -> f64 {
        let n = self.pixels();
        if n == 0 {
            return 0.0;
        }
        let mean = self.mean();
        let variance: f64 = self
            .histogram
            .iter()
            .enumerate()
            .map(|(level, &count)| (level as f64 - mean).powi(2) * count as f64)
            .sum::<f64>()
            / n as f64;
        variance.sqrt()
    }

    /// The lowest grey level at or below which at least `fraction` (0 to 1)
    /// of the pixels lie (0 for an empty histogram).
    pub fn percentile(&self, fraction: f64) -> u8 {
        let n = self.pixels();
        let wanted = (fraction.clamp(0.0, 1.0) * n as f64).ceil().max(1.0) as u64;
        let mut seen = 0;
        for (level, &count) in self.histogram.iter().enumerate() {
            seen += count;
            if seen >= wanted {
                return level as u8;
            }
        }
        0
    }

    /// Fraction of the pixels at or above `level`.
    pub fn fraction_at_or_above(&self, level: u8) -> f64 {
        let n = self.pixels();
        if n == 0 {
            return 0.0;
        }
        self.histogram[level as usize..].iter().sum::<u64>() as f64 / n as f64
    }

    /// Mean grey level of the image without its brightest `fraction` of
    /// pixels (between 0 and 1), so that a few lamps or windows in view do
    /// not dominate it. Pixels at the cut-off level are counted in part.
    pub fn trimmed_mean(&self, fraction: f64) -> f64 {
        let n = self.pixels();
        if n == 0 {
            return 0.0;
        }
        let keep = n as f64 * (1.0 - fraction.clamp(0.0, 1.0));
        if keep <= 0.0 {
            return self.percentile(0.0) as f64;
        }
        let (mut taken, mut sum) = (0.0, 0.0);
        for (level, &count) in self.histogram.iter().enumerate() {
            if taken >= keep {
                break;
            }
            let take = (count as f64).min(keep - taken);
            taken += take;
            sum += take * level as f64;
        }
        sum / taken
    }
}

impl fmt::Debug for CameraFrame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CameraFrame")
            .field("camera", &self.camera)
            .field("kind", &self.kind)
            .field("sequence", &self.sequence)
            .field("host_arrival_ns", &self.host_arrival_ns)
            .field("host_exposure_midpoint_ns", &self.host_exposure_midpoint_ns)
            .field("sensor_exposure_midpoint_ns", &self.sensor_exposure_midpoint_ns)
            .field("exposure_us", &self.exposure_us)
            .field("gain", &self.gain)
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two 3x2 images side by side under one metadata row, as a headset
    /// might deliver them.
    fn combined() -> Arc<[u8]> {
        let mut data = vec![0xee; 6]; // metadata row
        data.extend_from_slice(&[1, 2, 3, 10, 20, 30]);
        data.extend_from_slice(&[4, 5, 6, 40, 50, 60]);
        data.into()
    }

    #[test]
    fn views_of_a_shared_buffer_see_their_own_pixels() {
        let data = combined();
        let left = CameraFrame::new(data.clone(), 6, 6, 3, 2);
        let right = CameraFrame::new(data, 6 + 3, 6, 3, 2);
        assert_eq!(left.row(0), &[1, 2, 3]);
        assert_eq!(left.row(1), &[4, 5, 6]);
        assert_eq!(right.to_vec(), vec![10, 20, 30, 40, 50, 60]);
        assert_eq!(right.pixel(2, 1), 60);
        assert_eq!(left.mean_brightness(), 3.5);
        assert_eq!(right.mean_brightness(), 35.0);
    }

    #[test]
    fn buffer_accessors_describe_the_view() {
        let data = combined();
        let right = CameraFrame::new(data.clone(), 6 + 3, 6, 3, 2);
        assert!(Arc::ptr_eq(right.buffer(), &data));
        assert_eq!((right.buffer_offset(), right.stride()), (9, 6));
        assert_eq!(right.sensor_exposure_midpoint_ns, None);
    }

    #[test]
    fn statistics_from_the_histogram() {
        let data = combined();
        let right = CameraFrame::new(data, 6 + 3, 6, 3, 2);
        let stats = right.statistics(1);
        assert_eq!(stats.pixels(), 6);
        assert_eq!(stats.mean(), 35.0);
        assert_eq!(stats.percentile(0.5), 30);
        assert_eq!(stats.percentile(1.0), 60);
        assert_eq!(stats.percentile(0.0), 10);
        assert!((stats.fraction_at_or_above(50) - 2.0 / 6.0).abs() < 1e-12);
        // Without the brightest sixth (the 60), the mean is that of 10..50.
        assert!((stats.trimmed_mean(1.0 / 6.0) - 30.0).abs() < 1e-9);
        // Half of the 50 is cut as well.
        assert!((stats.trimmed_mean(0.25) - (10.0 + 20.0 + 30.0 + 40.0 + 25.0) / 4.5).abs() < 1e-9);
        let exact = ([10.0f64, 20.0, 30.0, 40.0, 50.0, 60.0]
            .iter()
            .map(|v| (v - 35.0).powi(2))
            .sum::<f64>()
            / 6.0)
            .sqrt();
        assert!((stats.std_dev() - exact).abs() < 1e-9);
        let mut both = stats.clone();
        both.merge(&stats);
        assert_eq!(both.pixels(), 12);
        assert_eq!(both.mean(), 35.0);
        assert_eq!(ImageStatistics::default().mean(), 0.0);
        // Every second pixel of every second row: 10 and 30.
        assert_eq!(right.statistics(2).mean(), 20.0);
    }

    #[test]
    #[should_panic(expected = "does not fit")]
    fn an_image_beyond_the_buffer_is_refused() {
        let _ = CameraFrame::new(combined(), 6 + 4, 6, 3, 2);
    }
}
