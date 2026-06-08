use std::sync::atomic::{AtomicU64, Ordering};

use crate::util::time::{Duration, Instant};

static SIMULATION_THREAD_NS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn note_simulation_thread() {
    if let Some(ns) = platform::thread_cpu_ns() {
        SIMULATION_THREAD_NS.store(ns, Ordering::Relaxed);
    }
}

pub(crate) fn calling_thread_cpu() -> Option<Duration> {
    platform::thread_cpu_ns().map(Duration::from_nanos)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct CpuTimes {
    main: u64,
    simulation: u64,
    process: u64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ThreadLoads {
    pub(crate) main: f32,
    pub(crate) simulation: f32,
    pub(crate) others: f32,
}

#[derive(Debug, Default)]
pub(crate) struct ThreadLoadSampler {
    previous: Option<(Instant, CpuTimes)>,
}

impl ThreadLoadSampler {

    pub(crate) fn sample(&mut self, now: Instant) -> Option<ThreadLoads> {
        let times = CpuTimes {
            main: platform::thread_cpu_ns()?,
            simulation: SIMULATION_THREAD_NS.load(Ordering::Relaxed),
            process: platform::process_cpu_ns()?,
        };
        let (then, before) = self.previous.replace((now, times))?;
        thread_loads(before, times, now.duration_since(then))
    }
}

fn thread_loads(before: CpuTimes, now: CpuTimes, wall: Duration) -> Option<ThreadLoads> {
    let wall_ns = wall.as_nanos();
    if wall_ns == 0 {
        return None;
    }
    let percent = |ns: u64| (ns as f64 * 100.0 / wall_ns as f64) as f32;

    let main = now.main.saturating_sub(before.main);
    let simulation = now.simulation.saturating_sub(before.simulation);
    let process = now.process.saturating_sub(before.process);
    Some(ThreadLoads {
        main: percent(main),
        simulation: percent(simulation),
        others: percent(process.saturating_sub(main.saturating_add(simulation))),
    })
}

#[cfg(windows)]
mod platform {

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThread() -> isize;
        fn GetCurrentProcess() -> isize;
        fn GetThreadTimes(
            thread: isize,
            creation_time: *mut u64,
            exit_time: *mut u64,
            kernel_time: *mut u64,
            user_time: *mut u64,
        ) -> i32;
        fn GetProcessTimes(
            process: isize,
            creation_time: *mut u64,
            exit_time: *mut u64,
            kernel_time: *mut u64,
            user_time: *mut u64,
        ) -> i32;
    }

    fn nanoseconds(read: i32, kernel: u64, user: u64) -> Option<u64> {
        (read != 0).then(|| kernel.saturating_add(user).saturating_mul(100))
    }

    pub(super) fn thread_cpu_ns() -> Option<u64> {
        let (mut creation, mut exit, mut kernel, mut user) = (0u64, 0u64, 0u64, 0u64);

        let read = unsafe {
            GetThreadTimes(
                GetCurrentThread(),
                &mut creation,
                &mut exit,
                &mut kernel,
                &mut user,
            )
        };
        nanoseconds(read, kernel, user)
    }

    pub(super) fn process_cpu_ns() -> Option<u64> {
        let (mut creation, mut exit, mut kernel, mut user) = (0u64, 0u64, 0u64, 0u64);

        let read = unsafe {
            GetProcessTimes(
                GetCurrentProcess(),
                &mut creation,
                &mut exit,
                &mut kernel,
                &mut user,
            )
        };
        nanoseconds(read, kernel, user)
    }
}

#[cfg(unix)]
mod platform {

    fn clock_ns(clock: libc::clockid_t) -> Option<u64> {

        let mut time: libc::timespec = unsafe { std::mem::zeroed() };

        let read = unsafe { libc::clock_gettime(clock, &mut time) };
        (read == 0).then(|| {
            (time.tv_sec as u64)
                .saturating_mul(1_000_000_000)
                .saturating_add(time.tv_nsec as u64)
        })
    }

    pub(super) fn thread_cpu_ns() -> Option<u64> {
        clock_ns(libc::CLOCK_THREAD_CPUTIME_ID)
    }

    pub(super) fn process_cpu_ns() -> Option<u64> {
        clock_ns(libc::CLOCK_PROCESS_CPUTIME_ID)
    }
}

#[cfg(not(any(windows, unix)))]
mod platform {
    pub(super) fn thread_cpu_ns() -> Option<u64> {
        None
    }

    pub(super) fn process_cpu_ns() -> Option<u64> {
        None
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::{CpuTimes, ThreadLoadSampler, thread_loads};
    use crate::util::time::{Duration, Instant};

    #[test]
    fn a_threads_load_is_its_cpu_time_as_a_share_of_one_core() {
        let before = CpuTimes {
            main: 1_000_000_000,
            simulation: 5_000_000_000,
            process: 9_000_000_000,
        };
        let now = CpuTimes {
            main: 1_900_000_000,
            simulation: 5_100_000_000,
            process: 11_500_000_000,
        };
        let loads = thread_loads(before, now, Duration::from_secs(1)).expect("a window");

        assert_eq!(
            (loads.main, loads.simulation, loads.others),
            (90.0, 10.0, 150.0)
        );

        let restarted = CpuTimes {
            simulation: 1,
            ..now
        };
        let loads = thread_loads(now, restarted, Duration::from_secs(1)).expect("a window");
        assert_eq!(
            (loads.main, loads.simulation, loads.others),
            (0.0, 0.0, 0.0)
        );
        assert_eq!(thread_loads(before, now, Duration::ZERO), None);
    }

    #[test]
    #[cfg(any(windows, unix))]
    fn the_sampler_reads_the_calling_threads_own_work() {
        let clock = || super::platform::thread_cpu_ns().expect("a thread clock");
        let mut sampler = ThreadLoadSampler::default();
        let started = Instant::now();
        assert_eq!(sampler.sample(started), None);
        let worked = clock() + 20_000_000;
        let mut spun = 0u64;
        while clock() < worked {
            spun = std::hint::black_box(spun.wrapping_add(1));
        }
        let now = Instant::now();
        let loads = sampler.sample(now).expect("a second sample");

        let wall = now.duration_since(started).as_secs_f32();
        assert!(loads.main * wall >= 1.9, "{loads:?} over {wall} s");
    }
}
