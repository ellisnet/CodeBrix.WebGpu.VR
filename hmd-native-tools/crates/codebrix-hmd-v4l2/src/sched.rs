//! Scheduling of the calling thread, with plain system calls: putting a
//! thread that must never delay the latency-critical ones (a recorder's
//! writer, an encoder) into the background, raising a thread's priority
//! where the system allows it, and reading what the thread runs with.
//!
//! On Linux, scheduling attributes belong to threads: every function here
//! acts on the calling thread only.

use std::io;

/// The scheduling policy of a thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Policy {
    /// The normal time-sharing policy (`SCHED_OTHER`), ordered by nice value.
    Normal,
    /// `SCHED_BATCH`: time-sharing, treated as CPU-bound (never favoured on
    /// wake-up).
    Batch,
    /// `SCHED_IDLE`: runs only on CPU time no normal thread wants; any normal
    /// thread waking on its CPU takes the CPU at once, and the kernel places
    /// waking threads on CPUs that run only such threads as if they were
    /// idle.
    Idle,
    /// A real-time policy (`SCHED_FIFO`, `SCHED_RR`) or another one.
    Other(i32),
}

/// Puts the calling thread into `SCHED_IDLE` (see [`Policy::Idle`]). Needs no
/// privileges.
pub fn set_current_thread_idle() -> io::Result<()> {
    set_policy(libc::SCHED_IDLE)
}

/// Puts the calling thread into `SCHED_BATCH` with its nice value unchanged.
/// Needs no privileges.
pub fn set_current_thread_batch() -> io::Result<()> {
    set_policy(libc::SCHED_BATCH)
}

fn set_policy(policy: libc::c_int) -> io::Result<()> {
    let param = libc::sched_param { sched_priority: 0 };
    // SAFETY: pid 0 names the calling thread; `param` is a valid
    // sched_param that lives for the duration of the call (priority 0 is the
    // only one the non-real-time policies accept).
    let result = unsafe { libc::sched_setscheduler(0, policy, &param) };
    if result == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// The calling thread's scheduling policy.
pub fn current_thread_policy() -> io::Result<Policy> {
    // SAFETY: pid 0 names the calling thread; the call only reads.
    let policy = unsafe { libc::sched_getscheduler(0) };
    match policy {
        -1 => Err(io::Error::last_os_error()),
        libc::SCHED_OTHER => Ok(Policy::Normal),
        libc::SCHED_BATCH => Ok(Policy::Batch),
        libc::SCHED_IDLE => Ok(Policy::Idle),
        other => Ok(Policy::Other(other)),
    }
}

/// Sets the calling thread's nice value (-20 highest priority, 19 lowest).
/// Raising the priority (a lower value than the thread has) needs
/// `CAP_SYS_NICE` or a large enough `RLIMIT_NICE` (see [`nice_floor`]).
pub fn set_current_thread_nice(nice: i32) -> io::Result<()> {
    let tid = current_thread_id();
    // SAFETY: setpriority with PRIO_PROCESS and a thread id acts on that one
    // thread on Linux; it takes plain integers and touches no memory of ours.
    let result = unsafe { libc::setpriority(libc::PRIO_PROCESS, tid, nice.clamp(-20, 19)) };
    if result == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// The calling thread's nice value.
pub fn current_thread_nice() -> io::Result<i32> {
    let tid = current_thread_id();
    // getpriority returns -1 both for a nice value of -1 and on failure:
    // errno tells them apart, so clear it first.
    // SAFETY: __errno_location returns the calling thread's errno slot,
    // valid for the thread's lifetime.
    unsafe { *libc::__errno_location() = 0 };
    // SAFETY: plain integer arguments; the call only reads.
    let nice = unsafe { libc::getpriority(libc::PRIO_PROCESS, tid) };
    if nice == -1 {
        let error = io::Error::last_os_error();
        if error.raw_os_error().unwrap_or(0) != 0 {
            return Err(error);
        }
    }
    Ok(nice)
}

/// The lowest (highest-priority) nice value this process may give its
/// threads without privileges, from `RLIMIT_NICE` (20 - limit; 0 when the
/// limit is 0, as by default). With `CAP_SYS_NICE` any value is allowed
/// regardless.
pub fn nice_floor() -> io::Result<i32> {
    let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: `limit` is a valid, writable rlimit for the duration of the
    // call.
    let result = unsafe { libc::getrlimit(libc::RLIMIT_NICE, &mut limit) };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    let cur = if limit.rlim_cur == libc::RLIM_INFINITY { 40 } else { limit.rlim_cur.min(40) as i32 };
    Ok(if cur == 0 { 0 } else { 20 - cur })
}

/// Asks for a short time slice for the calling thread (Linux 6.12 and
/// later, `sched_setattr` with `sched_runtime` under the normal policy; the
/// kernel keeps it between 0.1 and 100 ms). The fair scheduler lets a waking
/// thread with a shorter slice than the running one take the CPU at once,
/// instead of waiting until the running thread's slice (a few
/// milliseconds) ends: what a thread that sleeps until a deadline and then
/// does a little work needs when every CPU is busy. Needs no privileges;
/// policy and nice value are kept. Older kernels ignore the request (see
/// [`current_thread_slice`]).
pub fn set_current_thread_slice(slice: std::time::Duration) -> io::Result<()> {
    set_slice_ns(slice.as_nanos().clamp(1, u64::MAX as u128) as u64)
}

/// Gives the calling thread the scheduler's default time slice again (after
/// [`set_current_thread_slice`], or one inherited from the thread that
/// created it).
pub fn set_current_thread_default_slice() -> io::Result<()> {
    set_slice_ns(0)
}

fn set_slice_ns(ns: u64) -> io::Result<()> {
    let mut attr = current_attr()?;
    attr.sched_flags = 0;
    attr.sched_runtime = ns;
    attr.sched_deadline = 0;
    attr.sched_period = 0;
    // SAFETY: pid 0 names the calling thread; `attr` is a valid sched_attr
    // whose size field matches the structure passed; flags 0.
    let result = unsafe { libc::syscall(libc::SYS_sched_setattr, 0, &attr as *const libc::sched_attr, 0) };
    if result == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// The calling thread's time slice under the normal policies, as the kernel
/// reports it (`None` if it reports none, as before Linux 6.12).
pub fn current_thread_slice() -> io::Result<Option<std::time::Duration>> {
    let attr = current_attr()?;
    let normal = matches!(attr.sched_policy as i32, libc::SCHED_OTHER | libc::SCHED_BATCH | libc::SCHED_IDLE);
    Ok((normal && attr.sched_runtime > 0).then(|| std::time::Duration::from_nanos(attr.sched_runtime)))
}

fn current_attr() -> io::Result<libc::sched_attr> {
    let size = std::mem::size_of::<libc::sched_attr>() as u32;
    let mut attr = libc::sched_attr {
        size,
        sched_policy: 0,
        sched_flags: 0,
        sched_nice: 0,
        sched_priority: 0,
        sched_runtime: 0,
        sched_deadline: 0,
        sched_period: 0,
    };
    // SAFETY: pid 0 names the calling thread; `attr` is valid and writable
    // for `size` bytes, its own size; flags 0.
    let result = unsafe { libc::syscall(libc::SYS_sched_getattr, 0, &mut attr as *mut libc::sched_attr, size, 0) };
    if result == 0 { Ok(attr) } else { Err(io::Error::last_os_error()) }
}

/// The calling thread's kernel thread id.
pub fn current_thread_id() -> u32 {
    // The system call, not glibc's gettid() wrapper: that wrapper only exists from glibc 2.30,
    // and the shipped library must load on glibc 2.28 (the manylinux_2_28 floor; its link
    // failed with "undefined symbol: gettid"). The wrapper does nothing but this call.
    // SAFETY: gettid has no arguments and cannot fail.
    unsafe { libc::syscall(libc::SYS_gettid) as u32 }
}

/// The CPU the calling thread is running on (at the moment of the call).
pub fn current_cpu() -> Option<u32> {
    // SAFETY: sched_getcpu has no arguments; it returns -1 on failure.
    let cpu = unsafe { libc::sched_getcpu() };
    u32::try_from(cpu).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thread_can_go_to_the_background_and_its_priority_reads_back() {
        let handle = std::thread::spawn(|| {
            assert_eq!(current_thread_policy().unwrap(), Policy::Normal);
            // Relative to the nice value the test process was started with (0 normally,
            // more under `nice`): raising it needs no privilege, lowering it does, so a
            // fixed target of 10 failed when the tests ran under `nice -n 11` or more.
            let target = (current_thread_nice().unwrap() + 10).min(19);
            set_current_thread_nice(target).unwrap();
            assert_eq!(current_thread_nice().unwrap(), target);
            set_current_thread_batch().unwrap();
            assert_eq!(current_thread_policy().unwrap(), Policy::Batch);
            set_current_thread_idle().unwrap();
            assert_eq!(current_thread_policy().unwrap(), Policy::Idle);
            current_thread_id()
        });
        let tid = handle.join().unwrap();
        assert_ne!(tid, current_thread_id());
        // Only that thread changed.
        assert_eq!(current_thread_policy().unwrap(), Policy::Normal);
        assert!(nice_floor().unwrap() <= 20);
        assert!(current_cpu().is_some());
    }

    #[test]
    fn a_thread_can_ask_for_a_short_slice() {
        std::thread::spawn(|| {
            // The nice value this thread inherited: 0 normally, more when the tests run
            // under `nice`. Asking for a slice must leave it as it was.
            let nice = current_thread_nice().unwrap();
            let before = current_thread_slice().unwrap();
            set_current_thread_slice(std::time::Duration::from_micros(700)).unwrap();
            let after = current_thread_slice().unwrap();
            // Kernels before 6.12 report no slice and ignore the request.
            if before.is_some() {
                assert_eq!(after, Some(std::time::Duration::from_micros(700)));
                set_current_thread_default_slice().unwrap();
                assert_eq!(current_thread_slice().unwrap(), before);
            }
            assert_eq!(current_thread_policy().unwrap(), Policy::Normal);
            assert_eq!(current_thread_nice().unwrap(), nice);
        })
        .join()
        .unwrap();
    }
}
