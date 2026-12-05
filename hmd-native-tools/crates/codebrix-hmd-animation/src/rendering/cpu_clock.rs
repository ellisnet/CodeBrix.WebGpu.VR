//! The CPU clock of the renderer's MEASUREMENTS (internal): the CPU milliseconds of a render in
//! [`RenderStats`](crate::rendering::RenderStats). Nothing drawn ever reads it - what is drawn is
//! a function of the drawing's time only (the crate's rule). A monotonic `std::time::Instant`
//! counted from the first reading in the process.

use std::sync::OnceLock;
use std::time::Instant;

/// Milliseconds since the first call in this process. Never goes back.
pub(crate) fn now_ms() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0
}

/// The milliseconds from `start` (a reading of [`now_ms`]) to now; never below 0.
pub(crate) fn since_ms(start: f64) -> f64 {
    (now_ms() - start).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cpu_clock_moves_forward_in_milliseconds() {
        //Arrange
        let start = now_ms();
        //Act
        std::thread::sleep(std::time::Duration::from_millis(5));
        let later = now_ms();
        //Assert
        assert!(later - start >= 4.0, "{start} -> {later}");
        assert!(since_ms(start) >= 4.0);
        assert_eq!(since_ms(later + 1.0e9), 0.0, "never below 0");
    }

    #[test]
    fn a_frames_cpu_time_is_its_three_steps_and_starts_at_zero() {
        //Arrange
        let stats = crate::rendering::RenderStats { record_ms: 1.25, build_ms: 2.0, encode_ms: 0.5, ..Default::default() };
        //Act
        let total = stats.cpu_ms();
        //Assert
        assert_eq!(total, 3.75);
        assert_eq!(crate::rendering::RenderStats::default().cpu_ms(), 0.0);
    }
}
