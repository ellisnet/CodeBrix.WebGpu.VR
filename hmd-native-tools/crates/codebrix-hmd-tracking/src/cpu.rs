//! What this process's threads and the rest of the system get from the
//! CPUs, read from `/proc` (Linux): for telling apart the reasons a frame
//! was late. A render thread that waits for a CPU shows run-queue wait;
//! other programs keeping the CPUs busy show up as busy cores outside this
//! process. [`make_current_thread_responsive`] is what the latency-critical
//! threads do about it. (OBSERVED on the development laptop: a VR session drops
//! frames whenever another program loads the CPUs or the GPU, for instance a large
//! build; a first such stutter was wrongly blamed on the session's own recording until
//! these counters showed the other program.)

use std::path::Path;
use std::time::Duration;

use codebrix_hmd_v4l2::sched;

/// Time slice asked for by latency-critical threads (see
/// [`make_current_thread_responsive`]): shorter than the fair scheduler's
/// default (0.75 ms times 1 + log2 of the CPU count, at most 8 CPUs counted:
/// 3 ms on machines with 8 or more CPUs) and longer than what such a thread
/// does after waking (the render thread: about 0.6 ms; that figure's origin
/// is not recorded). Chosen; not derived from a measurement.
pub const RESPONSIVE_SLICE: Duration = Duration::from_millis(1);

/// The most a latency-critical thread raises its own priority when the
/// system allows it (nice value; chosen, not derived from a measurement).
pub const RESPONSIVE_NICE: i32 = -10;

/// What [`make_current_thread_responsive`] got.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Responsiveness {
    /// The thread's time slice as the kernel reports it (`None`: the kernel
    /// does not support per-thread slices; older than Linux 6.12).
    pub slice: Option<Duration>,
    /// The thread's nice value (0 unless the system allows raising it).
    pub nice: i32,
    /// The lowest nice value the system allows this process without
    /// privileges (0 by default; see `RLIMIT_NICE`).
    pub nice_floor: i32,
}

impl Responsiveness {
    /// One line for a log.
    pub fn describe(&self) -> String {
        let slice = match self.slice {
            Some(s) if s <= RESPONSIVE_SLICE => format!("short time slice {:.1} ms (wakes ahead of busy threads)", s.as_secs_f64() * 1e3),
            Some(s) => format!("time slice {:.1} ms", s.as_secs_f64() * 1e3),
            None => "default time slice (kernel without per-thread slices)".to_string(),
        };
        let nice = if self.nice < 0 {
            format!("nice {}", self.nice)
        } else {
            // A limits.conf 'nice' entry of N is the highest priority the user may take:
            // RLIMIT_NICE = 20 - N, which `nice_floor` turns back into N. So N =
            // RESPONSIVE_NICE is enough.
            format!("nice {} (raising it needs RLIMIT_NICE, e.g. a limits.conf 'nice' entry of {})", self.nice, RESPONSIVE_NICE)
        };
        format!("{slice}, {nice}")
    }
}

/// Prepares the calling thread for latency-critical work (the render loop,
/// the motion sensor reader): asks for a short time slice
/// ([`RESPONSIVE_SLICE`]; with Linux 6.12's scheduler a waking thread with a
/// shorter slice takes a busy CPU at once instead of waiting up to the
/// running thread's slice), and raises its priority towards
/// [`RESPONSIVE_NICE`] if the system allows that without privileges. Never
/// fails: what could not be done is reported in the result.
pub fn make_current_thread_responsive() -> Responsiveness {
    let _ = sched::set_current_thread_slice(RESPONSIVE_SLICE);
    let floor = sched::nice_floor().unwrap_or(0);
    let current = sched::current_thread_nice().unwrap_or(0);
    let wanted = RESPONSIVE_NICE.max(floor);
    if wanted < current {
        let _ = sched::set_current_thread_nice(wanted);
    }
    Responsiveness {
        slice: sched::current_thread_slice().ok().flatten(),
        nice: sched::current_thread_nice().unwrap_or(current),
        nice_floor: floor,
    }
}

/// Scheduler counters of one thread of this process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadSched {
    /// Kernel thread id.
    pub tid: u32,
    /// Thread name (`comm`).
    pub name: String,
    /// Time spent running on a CPU, nanoseconds.
    pub run_ns: u64,
    /// Time spent runnable but waiting for a CPU (run-queue wait),
    /// nanoseconds.
    pub wait_ns: u64,
    /// Times the thread got a CPU.
    pub timeslices: u64,
    /// Times the thread was taken off a CPU against its will (preempted).
    pub involuntary_switches: u64,
}

impl ThreadSched {
    /// Every thread of this process (`/proc/self/task/*/schedstat`, `comm`
    /// and `status`). Threads whose files cannot be read are left out.
    pub fn sample_all() -> Vec<ThreadSched> {
        let mut out = Vec::new();
        let Ok(dir) = std::fs::read_dir("/proc/self/task") else { return out };
        for entry in dir.flatten() {
            let Some(tid) = entry.file_name().to_str().and_then(|t| t.parse().ok()) else { continue };
            if let Some(t) = Self::read(tid, &entry.path()) {
                out.push(t);
            }
        }
        out
    }

    fn read(tid: u32, dir: &Path) -> Option<ThreadSched> {
        let schedstat = std::fs::read_to_string(dir.join("schedstat")).ok()?;
        let mut fields = schedstat.split_whitespace().map(|v| v.parse::<u64>().ok());
        let run_ns = fields.next()??;
        let wait_ns = fields.next()??;
        let timeslices = fields.next()??;
        let name = std::fs::read_to_string(dir.join("comm")).unwrap_or_default().trim().to_string();
        let involuntary_switches = std::fs::read_to_string(dir.join("status"))
            .ok()
            .and_then(|s| {
                s.lines()
                    .find_map(|l| l.strip_prefix("nonvoluntary_ctxt_switches:"))
                    .and_then(|v| v.trim().parse().ok())
            })
            .unwrap_or(0);
        Some(ThreadSched { tid, name, run_ns, wait_ns, timeslices, involuntary_switches })
    }
}

/// What one thread got over a stretch of time (see [`thread_use`]).
#[derive(Debug, Clone, PartialEq)]
pub struct ThreadUse {
    /// Thread name.
    pub name: String,
    /// Kernel thread id.
    pub tid: u32,
    /// CPU time, percent of one core.
    pub cpu_percent: f64,
    /// Run-queue wait per second of wall time, milliseconds.
    pub wait_ms_per_s: f64,
    /// Mean run-queue wait each time the thread got a CPU, microseconds.
    pub mean_wait_us: f64,
    /// Preemptions per second.
    pub preemptions_per_s: f64,
}

/// Per-thread use between two samples taken `seconds` apart, busiest first.
/// Threads that were not there at `before` count from zero.
pub fn thread_use(before: &[ThreadSched], after: &[ThreadSched], seconds: f64) -> Vec<ThreadUse> {
    let seconds = seconds.max(1e-9);
    let mut out: Vec<ThreadUse> = after
        .iter()
        .map(|a| {
            let b = before.iter().find(|b| b.tid == a.tid);
            let d = |f: fn(&ThreadSched) -> u64| f(a).saturating_sub(b.map_or(0, f));
            let slices = d(|t| t.timeslices);
            ThreadUse {
                name: a.name.clone(),
                tid: a.tid,
                cpu_percent: 100.0 * d(|t| t.run_ns) as f64 * 1e-9 / seconds,
                wait_ms_per_s: d(|t| t.wait_ns) as f64 * 1e-6 / seconds,
                mean_wait_us: if slices == 0 { 0.0 } else { d(|t| t.wait_ns) as f64 * 1e-3 / slices as f64 },
                preemptions_per_s: d(|t| t.involuntary_switches) as f64 / seconds,
            }
        })
        .collect();
    out.sort_by(|a, b| b.cpu_percent.total_cmp(&a.cpu_percent));
    out
}

/// Clock ticks per second of `/proc/stat` and `/proc/self/stat` (`USER_HZ`,
/// 100 on every Linux architecture's user ABI).
const TICKS_PER_SECOND: f64 = 100.0;

/// CPU time of the whole system and of this process, in clock ticks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpuTimes {
    /// Busy time of all CPUs together (everything but idle and I/O wait).
    pub system_busy: u64,
    /// This process's user and system time.
    pub process: u64,
    /// Number of CPUs.
    pub cpus: u32,
}

impl CpuTimes {
    /// Reads `/proc/stat` and `/proc/self/stat`.
    pub fn sample() -> Option<CpuTimes> {
        let stat = std::fs::read_to_string("/proc/stat").ok()?;
        let (system_busy, cpus) = parse_proc_stat(&stat)?;
        let own = std::fs::read_to_string("/proc/self/stat").ok()?;
        Some(CpuTimes { system_busy, process: parse_process_ticks(&own)?, cpus })
    }

    /// CPUs kept busy by everything except this process between `before`
    /// and this sample, taken `seconds` apart (a mean: 2.0 means two whole
    /// CPUs' worth).
    pub fn others_busy_since(&self, before: &CpuTimes, seconds: f64) -> f64 {
        let system = self.system_busy.saturating_sub(before.system_busy) as f64;
        let own = self.process.saturating_sub(before.process) as f64;
        ((system - own) / TICKS_PER_SECOND / seconds.max(1e-9)).max(0.0)
    }
}

/// Busy ticks over all CPUs and the number of CPUs, from `/proc/stat`.
fn parse_proc_stat(text: &str) -> Option<(u64, u32)> {
    let mut busy = None;
    let mut cpus = 0;
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        match fields.next() {
            Some("cpu") => {
                let v: Vec<u64> = fields.filter_map(|f| f.parse().ok()).collect();
                // user nice system idle iowait irq softirq steal (guest time
                // is already counted in user).
                if v.len() < 8 {
                    return None;
                }
                busy = Some(v[0] + v[1] + v[2] + v[5] + v[6] + v[7]);
            }
            Some(name) if name.starts_with("cpu") => cpus += 1,
            _ => {}
        }
    }
    Some((busy?, cpus))
}

/// User plus system ticks from `/proc/<pid>/stat` (fields 14 and 15; the
/// name in parentheses may contain spaces).
fn parse_process_ticks(text: &str) -> Option<u64> {
    let rest = &text[text.rfind(')')? + 1..];
    let fields: Vec<&str> = rest.split_whitespace().collect();
    // After the name: state is field 3, so utime (14) is index 11.
    let utime: u64 = fields.get(11)?.parse().ok()?;
    let stime: u64 = fields.get(12)?.parse().ok()?;
    Some(utime + stime)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_suggested_limits_entry_is_exactly_the_nice_value_asked_for() {
        let r = Responsiveness { slice: None, nice: 0, nice_floor: 0 };
        assert!(r.describe().ends_with(&format!("limits.conf 'nice' entry of {RESPONSIVE_NICE})")), "{}", r.describe());
    }

    #[test]
    fn proc_files_are_parsed() {
        let stat = "cpu  100 5 50 1000 20 3 2 1 7 0\ncpu0 50 2 25 500 10 1 1 0 0 0\ncpu1 50 3 25 500 10 2 1 1 0 0\nintr 1\n";
        assert_eq!(parse_proc_stat(stat), Some((161, 2)));
        let own = "1234 (hmd demo (x)) S 1 2 3 4 5 6 7 8 9 10 250 40 0 0 20 0 9 0 1000 0 0";
        assert_eq!(parse_process_ticks(own), Some(290));
    }

    #[test]
    fn this_process_and_system_can_be_sampled() {
        let before = ThreadSched::sample_all();
        assert!(!before.is_empty());
        let t0 = CpuTimes::sample().expect("/proc/stat");
        assert!(t0.cpus >= 1);
        std::hint::black_box(crate::offline::frame_work(2_000_000));
        let after = ThreadSched::sample_all();
        let uses = thread_use(&before, &after, 1.0);
        assert!(uses.iter().any(|u| u.cpu_percent > 0.0));
        let t1 = CpuTimes::sample().expect("/proc/stat");
        assert!(t1.others_busy_since(&t0, 1.0) >= 0.0);
    }
}
