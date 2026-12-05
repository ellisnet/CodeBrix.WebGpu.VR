//! Summaries of measured times.

/// Mean, median, 99th percentile and largest of a set of values (any unit).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimeStats {
    /// Mean.
    pub mean: f64,
    /// Median.
    pub p50: f64,
    /// 99th percentile.
    pub p99: f64,
    /// Largest.
    pub max: f64,
    /// Number of values.
    pub count: usize,
}

impl TimeStats {
    /// The summary of `values` (`None` if there are none).
    pub fn of(values: &[f64]) -> Option<Self> {
        if values.is_empty() {
            return None;
        }
        let mut v = values.to_vec();
        v.sort_by(f64::total_cmp);
        let at = |q: f64| v[((v.len() as f64 - 1.0) * q).round() as usize];
        Some(Self { mean: v.iter().sum::<f64>() / v.len() as f64, p50: at(0.5), p99: at(0.99), max: v[v.len() - 1], count: v.len() })
    }

    /// "mean a, median b, p99 c, max d" with `unit` after each.
    pub fn describe(&self, unit: &str) -> String {
        format!("mean {:.1} {unit}, median {:.1} {unit}, p99 {:.1} {unit}, max {:.1} {unit} (n = {})", self.mean, self.p50, self.p99, self.max, self.count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_of_a_known_set() {
        let s = TimeStats::of(&[4.0, 1.0, 3.0, 2.0, 100.0]).unwrap();
        assert_eq!((s.mean, s.p50, s.max, s.count), (22.0, 3.0, 100.0, 5));
        assert!(TimeStats::of(&[]).is_none());
    }
}
