//! Relating a device's clock to the host's clock.
//!
//! Used for the headset's motion sensor (`codebrix_hmd_wmr::device`: sensor time to host
//! time, so camera frames, stamped on the host, can be put on the sensor's clock),
//! for each motion controller (`codebrix_hmd_wmr::controller::led`: the controller's clock,
//! to stamp the LED timesync packets; `codebrix-hmd-tracking`'s controller_position: the
//! controllers' samples moved onto the headset clock), and offline by the recorder
//! and tools. Monado relates its clocks with a windowed minimum-skew tracker
//! instead (THIRD-PARTY-NOTICES.txt, 1.20); this estimator was written for this
//! project.
//!
//! The clocks involved: the headset's motion sensor counts 100 ns ticks of its own
//! (about 1000 samples a second, reported 4 at a time); each controller counts 100 ns
//! ticks of its own, reset by the LED sync at start (200 samples a second); camera frames
//! carry no device time and are stamped with the host's `CLOCK_MONOTONIC` on arrival.
//! The headset driver uses the default estimator (one-second buckets, the last 60); the
//! controllers' LED sync uses 250 ms buckets, the last 40 (10 s). The head tracking's
//! orientation filter maps its samples with a simpler running lower envelope of its own
//! (the private `ClockMapping` in `tracking.rs`).

use std::collections::VecDeque;

/// Estimates how a device clock relates to a host clock, from pairs of
/// (device time of an event, host time at which the host received it).
///
/// Every message reaches the host some time after the device stamped it,
/// and that delay varies, but it is never shorter than the shortest delay.
/// The estimator therefore keeps, per bucket of device time, the sample with
/// the smallest `host - device` difference (the lower envelope), and fits a
/// straight line through those minima. The line's slope is the relative
/// drift of the two clocks; its value is the device-to-host offset plus the
/// shortest transport delay, which the estimator cannot see and which is
/// therefore included in every conversion.
#[derive(Debug, Clone)]
pub struct ClockEstimator {
    bucket_ns: u64,
    max_buckets: usize,
    /// Completed and current buckets: (device time, minimum host - device).
    buckets: VecDeque<(u64, i64)>,
    samples: u64,
}

impl Default for ClockEstimator {
    /// One-second buckets, the last 60 kept.
    fn default() -> Self {
        Self::new(1_000_000_000, 60)
    }
}

impl ClockEstimator {
    /// Bucket minima farther than this from the median of the minima are left out of
    /// the fit, nanoseconds. 10 ms is CHOSEN, not derived from a measurement: far
    /// below the stray of about 130 ms that it was added for (the motion
    /// controllers' stale first timestamp; see the private `fit`) and far above the
    /// scatter of honest bucket minima, which is the transport jitter.
    pub const OUTLIER_NS: i64 = 10_000_000;

    /// Creates an estimator that keeps the minimum of every `bucket_ns`
    /// nanoseconds of device time, for the last `max_buckets` buckets.
    ///
    /// # Panics
    ///
    /// If `bucket_ns` or `max_buckets` is zero.
    pub fn new(bucket_ns: u64, max_buckets: usize) -> Self {
        assert!(bucket_ns > 0 && max_buckets > 0);
        Self {
            bucket_ns,
            max_buckets,
            buckets: VecDeque::new(),
            samples: 0,
        }
    }

    /// Adds one observation. Observations must arrive in device-time order;
    /// one older than the current bucket is ignored.
    pub fn add(&mut self, device_ns: u64, host_ns: u64) {
        let offset = host_ns as i64 - device_ns as i64;
        let bucket = device_ns / self.bucket_ns;
        match self.buckets.back_mut() {
            Some((last_device, last_offset)) if *last_device / self.bucket_ns == bucket => {
                if offset < *last_offset {
                    *last_device = device_ns;
                    *last_offset = offset;
                }
            }
            Some((last_device, _)) if *last_device / self.bucket_ns > bucket => return,
            _ => {
                self.buckets.push_back((device_ns, offset));
                if self.buckets.len() > self.max_buckets {
                    self.buckets.pop_front();
                }
            }
        }
        self.samples += 1;
    }

    /// Number of observations added.
    pub fn sample_count(&self) -> u64 {
        self.samples
    }

    /// The fitted line: (reference device time, offset there, slope). With three
    /// buckets or more, buckets whose minimum lies more than [`Self::OUTLIER_NS`] from
    /// the median of the minima are left out (a stray timestamp; transport jitter moves
    /// honest minima far less than that): one such bucket in a least-squares line skews
    /// it for as long as it stays in the window. A known source of such strays: the
    /// motion controllers' first status report after the start commands still carries
    /// the clock from before the device-time reset (see `TimestampGuard` in
    /// `codebrix_hmd_wmr::controller::protocol`, which drops it before it gets here).
    fn fit(&self) -> Option<(f64, f64, f64)> {
        let &(first, _) = self.buckets.front()?;
        let x0 = first as f64;
        let mut kept: Vec<(u64, i64)> = self.buckets.iter().copied().collect();
        if kept.len() >= 3 {
            let mut offsets: Vec<i64> = kept.iter().map(|b| b.1).collect();
            offsets.sort_unstable();
            let median = offsets[offsets.len() / 2];
            let inliers: Vec<(u64, i64)> = kept.iter().copied().filter(|b| (b.1 - median).abs() <= Self::OUTLIER_NS).collect();
            if inliers.len() >= 2 {
                kept = inliers;
            }
        }
        let n = kept.len();
        let points: Vec<(f64, f64)> = kept
            .iter()
            .map(|&(d, o)| (d as f64 - x0, o as f64))
            .collect();
        let mean_x = points.iter().map(|p| p.0).sum::<f64>() / n as f64;
        let mean_y = points.iter().map(|p| p.1).sum::<f64>() / n as f64;
        let sxx: f64 = points.iter().map(|p| (p.0 - mean_x).powi(2)).sum();
        // With a single bucket (or all minima at one moment) the drift is
        // unknown; assume none.
        let slope = if n < 2 || sxx <= 0.0 {
            0.0
        } else {
            points
                .iter()
                .map(|p| (p.0 - mean_x) * (p.1 - mean_y))
                .sum::<f64>()
                / sxx
        };
        Some((x0 + mean_x, mean_y, slope))
    }

    /// Estimated `host - device` at a device time, in nanoseconds.
    pub fn offset_ns(&self, device_ns: u64) -> Option<f64> {
        let (x, y, slope) = self.fit()?;
        Some(y + slope * (device_ns as f64 - x))
    }

    /// Converts a device time to host time.
    pub fn device_to_host(&self, device_ns: u64) -> Option<u64> {
        let offset = self.offset_ns(device_ns)?;
        Some((device_ns as f64 + offset).round().max(0.0) as u64)
    }

    /// Converts a host time to device time.
    pub fn host_to_device(&self, host_ns: u64) -> Option<u64> {
        let (x, y, slope) = self.fit()?;
        // host = d + y + slope (d - x)  =>  d = (host - y + slope x) / (1 + slope)
        let device = (host_ns as f64 - y + slope * x) / (1.0 + slope);
        Some(device.round().max(0.0) as u64)
    }

    /// Estimated rate difference of the two clocks in parts per million
    /// (positive: the host clock runs faster than the device clock).
    pub fn drift_ppm(&self) -> Option<f64> {
        (self.buckets.len() >= 2).then(|| self.fit().map(|f| f.2 * 1e6))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pseudo-random delay between 0.1 and 2.1 ms.
    fn delay(i: u64) -> u64 {
        100_000 + (i.wrapping_mul(2_654_435_761) % 2_000_000)
    }

    #[test]
    fn offset_and_drift_are_recovered_from_jittery_arrivals() {
        let mut clock = ClockEstimator::new(500_000_000, 100);
        // The host clock runs 20 ppm fast and is 5 s ahead of the device.
        let host_of = |device: u64| (device as f64 * (1.0 + 20e-6)) as u64 + 5_000_000_000;
        for i in 0..10_000u64 {
            let device = 1_000_000_000_000 + i * 1_000_000; // 1 kHz for 10 s
            clock.add(device, host_of(device) + delay(i));
        }
        assert_eq!(clock.sample_count(), 10_000);
        let drift = clock.drift_ppm().unwrap();
        assert!((drift - 20.0).abs() < 1.0, "drift {drift}");
        let device = 1_000_000_000_000 + 5_000_000_000;
        let host = clock.device_to_host(device).unwrap();
        // Off by about the minimum delay (0.1 ms), not by the jitter.
        let error = host as i64 - host_of(device) as i64;
        assert!((90_000..200_000).contains(&error), "error {error} ns");
        let back = clock.host_to_device(host).unwrap();
        assert!((back as i64 - device as i64).abs() <= 1, "{back} vs {device}");
    }

    #[test]
    fn a_single_bucket_gives_a_constant_offset() {
        let mut clock = ClockEstimator::default();
        assert!(clock.offset_ns(0).is_none());
        clock.add(1_000, 11_000);
        clock.add(2_000, 11_500);
        clock.add(3_000, 13_000);
        assert_eq!(clock.offset_ns(0), Some(9_500.0));
        assert_eq!(clock.drift_ppm(), None);
        assert_eq!(clock.host_to_device(20_000), Some(10_500));
    }

    #[test]
    fn old_observations_are_ignored() {
        let mut clock = ClockEstimator::new(1_000, 10);
        clock.add(5_000, 6_000);
        clock.add(1_000, 1_100);
        assert_eq!(clock.offset_ns(5_000), Some(1_000.0));
    }

    /// One bucket 130 ms off the line (a stray first timestamp) does not skew the fit.
    #[test]
    fn a_stray_bucket_is_left_out_of_the_fit() {
        let mut clock = ClockEstimator::new(250_000_000, 40);
        let host_of = |device: u64| device + 7_000_000_000;
        clock.add(1_000_000, host_of(1_000_000) + 130_000_000);
        for i in 1..1_600u64 {
            let device = 300_000_000 + i * 5_000_000; // 200 Hz for 8 s (the stray stays in the window)
            clock.add(device, host_of(device) + delay(i));
        }
        let device = 8_000_000_000;
        let error = clock.device_to_host(device).unwrap() as i64 - host_of(device) as i64;
        assert!((0..400_000).contains(&error), "error {error} ns");
    }
}
