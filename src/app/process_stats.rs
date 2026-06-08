use std::time::Instant;

use crate::sim::telemetry::ProcessStats;

const THREAD_REFRESH: std::time::Duration = std::time::Duration::from_secs(1);

#[derive(Debug, Default)]
pub struct ProcessStatsSampler {
    last_cpu_seconds: f64,
    last_instant: Option<Instant>,
    threads: u32,
    last_thread_poll: Option<Instant>,
}

impl ProcessStatsSampler {

    pub fn sample(&mut self) -> ProcessStats {
        let cores = logical_cores();
        let now = Instant::now();
        let (cpu_seconds, working_set_bytes, peak_working_set_bytes) = platform::read_cpu_memory();

        let cpu_percent = match (self.last_instant, self.last_cpu_seconds) {
            (Some(previous_instant), previous_cpu) => {
                let wall = now.duration_since(previous_instant).as_secs_f64();
                let used = cpu_seconds - previous_cpu;
                if wall > 0.0 && used >= 0.0 {
                    ((used / wall / cores as f64 * 100.0) as f32).clamp(0.0, 100.0)
                } else {
                    0.0
                }
            }
            _ => 0.0,
        };
        self.last_cpu_seconds = cpu_seconds;
        self.last_instant = Some(now);

        let last_poll = self.last_thread_poll;
        if last_poll.is_none_or(|previous| now.duration_since(previous) >= THREAD_REFRESH) {
            self.threads = platform::thread_count();
            self.last_thread_poll = Some(now);
        }

        ProcessStats {
            cpu_percent,
            cpu_cores: cores,
            working_set_mb: bytes_to_mb(working_set_bytes),
            peak_working_set_mb: bytes_to_mb(peak_working_set_bytes),
            threads: self.threads,
            gpu_adapter: None,
            gpu_texture_mb: 0.0,
        }
    }
}

fn logical_cores() -> u32 {
    static CORES: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *CORES.get_or_init(|| {
        std::thread::available_parallelism()
            .map(|value| value.get() as u32)
            .unwrap_or(1)
            .max(1)
    })
}

fn bytes_to_mb(bytes: u64) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

#[cfg(windows)]
mod platform {

    const TH32CS_SNAPTHREAD: u32 = 0x0000_0004;
    const INVALID_HANDLE_VALUE: isize = -1;

    #[repr(C)]
    struct ProcessMemoryCounters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }

    #[repr(C)]
    struct ThreadEntry32 {
        size: u32,
        usage: u32,
        thread_id: u32,
        owner_process_id: u32,
        base_priority: i32,
        delta_priority: i32,
        flags: u32,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> isize;
        fn GetProcessId(process: isize) -> u32;
        fn GetProcessTimes(
            process: isize,
            creation_time: *mut u64,
            exit_time: *mut u64,
            kernel_time: *mut u64,
            user_time: *mut u64,
        ) -> i32;
        fn CreateToolhelp32Snapshot(flags: u32, process_id: u32) -> isize;
        fn Thread32First(snapshot: isize, entry: *mut ThreadEntry32) -> i32;
        fn Thread32Next(snapshot: isize, entry: *mut ThreadEntry32) -> i32;
        fn CloseHandle(object: isize) -> i32;
    }

    #[link(name = "psapi")]
    unsafe extern "system" {
        fn GetProcessMemoryInfo(
            process: isize,
            counters: *mut ProcessMemoryCounters,
            size: u32,
        ) -> i32;
    }

    pub(super) fn read_cpu_memory() -> (f64, u64, u64) {

        unsafe {
            let process = GetCurrentProcess();

            let mut creation = 0u64;
            let mut exit = 0u64;
            let mut kernel = 0u64;
            let mut user = 0u64;
            let cpu_seconds = if GetProcessTimes(
                process,
                &mut creation,
                &mut exit,
                &mut kernel,
                &mut user,
            ) != 0
            {

                ((kernel + user) as f64) / 1.0e7
            } else {
                0.0
            };

            let mut counters = ProcessMemoryCounters {
                cb: std::mem::size_of::<ProcessMemoryCounters>() as u32,
                page_fault_count: 0,
                peak_working_set_size: 0,
                working_set_size: 0,
                quota_peak_paged_pool_usage: 0,
                quota_paged_pool_usage: 0,
                quota_peak_non_paged_pool_usage: 0,
                quota_non_paged_pool_usage: 0,
                pagefile_usage: 0,
                peak_pagefile_usage: 0,
            };
            let (working, peak) = if GetProcessMemoryInfo(
                process,
                &mut counters,
                std::mem::size_of::<ProcessMemoryCounters>() as u32,
            ) != 0
            {
                (
                    counters.working_set_size as u64,
                    counters.peak_working_set_size as u64,
                )
            } else {
                (0, 0)
            };

            (cpu_seconds, working, peak)
        }
    }

    pub(super) fn thread_count() -> u32 {

        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
            if snapshot == INVALID_HANDLE_VALUE || snapshot == 0 {
                return 0;
            }
            let own_pid = GetProcessId(GetCurrentProcess());
            let mut entry = ThreadEntry32 {
                size: std::mem::size_of::<ThreadEntry32>() as u32,
                usage: 0,
                thread_id: 0,
                owner_process_id: 0,
                base_priority: 0,
                delta_priority: 0,
                flags: 0,
            };
            let mut count = 0u32;
            if Thread32First(snapshot, &mut entry) != 0 {
                loop {
                    if entry.owner_process_id == own_pid {
                        count += 1;
                    }
                    if Thread32Next(snapshot, &mut entry) == 0 {
                        break;
                    }
                }
            }
            CloseHandle(snapshot);
            count
        }
    }
}

#[cfg(target_os = "linux")]
mod platform {

    pub(super) fn read_cpu_memory() -> (f64, u64, u64) {
        let cpu_seconds = std::fs::read_to_string("/proc/self/stat")
            .ok()
            .and_then(|stat| {

                let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
                cpu_seconds_from_stat(&stat, hz)
            })
            .unwrap_or(0.0);

        let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(0) as u64;
        let resident_pages = std::fs::read_to_string("/proc/self/statm")
            .ok()
            .and_then(|statm| {
                statm
                    .split_whitespace()
                    .nth(1)
                    .and_then(|value| value.parse::<u64>().ok())
            })
            .unwrap_or(0);
        let working = resident_pages.saturating_mul(page_size);
        let peak_bytes = std::fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|status| {
                status.lines().find_map(|line| {
                    let rest = line.strip_prefix("VmHWM:")?;
                    rest.split_whitespace().next()?.parse::<u64>().ok()
                })
            })
            .map(|kib| kib.saturating_mul(1024))
            .unwrap_or(working);
        (cpu_seconds, working, peak_bytes.max(working))
    }

    fn cpu_seconds_from_stat(stat: &str, ticks_per_second: libc::c_long) -> Option<f64> {
        if ticks_per_second <= 0 {
            return None;
        }
        let after_comm = stat.rsplit_once(") ")?.1;
        let fields: Vec<&str> = after_comm.split_whitespace().collect();

        let utime: f64 = fields.get(11)?.parse().ok()?;
        let stime: f64 = fields.get(12)?.parse().ok()?;
        Some((utime + stime) / ticks_per_second as f64)
    }

    pub(super) fn thread_count() -> u32 {
        std::fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|status| {
                status.lines().find_map(|line| {
                    let rest = line.strip_prefix("Threads:")?;
                    rest.trim().parse::<u32>().ok()
                })
            })
            .unwrap_or(0)
    }
}

#[cfg(target_os = "macos")]
mod platform {
    fn task_info() -> Option<libc::proc_taskinfo> {
        let mut info = std::mem::MaybeUninit::<libc::proc_taskinfo>::uninit();
        let size = std::mem::size_of::<libc::proc_taskinfo>() as libc::c_int;

        let written = unsafe {
            libc::proc_pidinfo(
                libc::getpid(),
                libc::PROC_PIDTASKINFO,
                0,
                info.as_mut_ptr().cast(),
                size,
            )
        };

        (written == size).then(|| unsafe { info.assume_init() })
    }

    pub(super) fn read_cpu_memory() -> (f64, u64, u64) {
        let working = task_info().map_or(0, |info| info.pti_resident_size);
        let mut usage = std::mem::MaybeUninit::<libc::rusage>::uninit();

        if unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) } != 0 {
            return (0.0, working, working);
        }

        let usage = unsafe { usage.assume_init() };
        let seconds = |time: libc::timeval| time.tv_sec as f64 + time.tv_usec as f64 / 1e6;

        (
            seconds(usage.ru_utime) + seconds(usage.ru_stime),
            working,
            (usage.ru_maxrss.max(0) as u64).max(working),
        )
    }

    pub(super) fn thread_count() -> u32 {

        task_info().map_or(0, |info| info.pti_threadnum.max(0) as u32)
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
mod platform {
    pub(super) fn read_cpu_memory() -> (f64, u64, u64) {
        (0.0, 0, 0)
    }

    pub(super) fn thread_count() -> u32 {
        0
    }
}
