//! The few system calls the standard library does not offer.
use lagcam_core::model::Ns;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: libc::c_int) {
    STOP.store(true, Relaxed);
}

/// Ctrl-C and a polite kill end the program in the normal way, so the recording is always removed.
pub fn catch_signals() {
    for s in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
        // SAFETY: the handler only stores into an atomic.
        unsafe {
            let mut a: libc::sigaction = std::mem::zeroed();
            a.sa_sigaction = on_signal as extern "C" fn(libc::c_int) as usize;
            libc::sigaction(s, &a, std::ptr::null_mut());
        }
    }
}

pub fn stopped() -> bool {
    STOP.load(Relaxed)
}

/// Sleeps, but unlike the standard library wakes up for a signal.
pub fn sleep_ms(ms: i32) {
    // SAFETY: poll with no descriptors only waits.
    unsafe { libc::poll(std::ptr::null_mut(), 0, ms.max(0)) };
}

pub fn clock(id: libc::clockid_t) -> Ns {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: writes into our own timespec.
    unsafe { libc::clock_gettime(id, &mut t) };
    t.tv_sec as Ns * 1_000_000_000 + t.tv_nsec as Ns
}
pub fn now() -> Ns {
    clock(libc::CLOCK_MONOTONIC)
}

/// Ties the calling thread to one processor.
pub fn pin(cpu: usize) {
    // SAFETY: a zeroed set is valid; CPU_SET stays inside it for cpu < 1024.
    unsafe {
        let mut s: libc::cpu_set_t = std::mem::zeroed();
        libc::CPU_SET(cpu.min(1023), &mut s);
        libc::sched_setaffinity(0, std::mem::size_of_val(&s), &s);
    }
}

pub fn tid() -> u32 {
    // SAFETY: no arguments.
    unsafe { libc::syscall(libc::SYS_gettid) as u32 }
}

/// The calling thread runs only when nobody else wants the processor.
pub fn only_when_idle() {
    // SAFETY: plain parameters.
    unsafe {
        let p: libc::sched_param = std::mem::zeroed();
        libc::sched_setscheduler(0, libc::SCHED_IDLE, &p);
    }
}

/// Timers of the calling thread fire on time instead of up to 50 microseconds late.
pub fn sharp_timers() {
    // SAFETY: plain parameters.
    unsafe { libc::prctl(libc::PR_SET_TIMERSLACK, 1u64) };
}

pub fn sleep_until(t: Ns) {
    let t = libc::timespec { tv_sec: (t / 1_000_000_000) as i64, tv_nsec: (t % 1_000_000_000) as i64 };
    // SAFETY: reads our own timespec.
    unsafe { libc::clock_nanosleep(libc::CLOCK_MONOTONIC, libc::TIMER_ABSTIME, &t, std::ptr::null_mut()) };
}

/// After looking at a recording: hand the memory back to the system at once.
pub fn give_back_memory() {
    #[cfg(target_env = "gnu")]
    // SAFETY: no pointers involved.
    unsafe { libc::malloc_trim(0) };
}

/// Processor time of finished child programs.
pub fn children_ns() -> Ns {
    // SAFETY: writes into our own zeroed struct.
    let u = unsafe {
        let mut u: libc::rusage = std::mem::zeroed();
        libc::getrusage(libc::RUSAGE_CHILDREN, &mut u);
        u
    };
    let ns = |t: libc::timeval| t.tv_sec as Ns * 1_000_000_000 + t.tv_usec as Ns * 1000;
    ns(u.ru_utime) + ns(u.ru_stime)
}
