#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct CoreTicks {
    busy: u64,
    total: u64,
}

#[derive(Debug, Default)]
pub(crate) struct CoreLoadSampler {
    previous: Vec<CoreTicks>,
}

impl CoreLoadSampler {

    pub(crate) fn sample(&mut self) -> Option<Vec<f32>> {
        let now = platform::core_ticks()?;
        let loads = core_loads(&self.previous, &now);
        self.previous = now;
        loads
    }
}

pub(crate) fn allowed_cores() -> Option<(u32, u32)> {
    #[cfg(windows)]
    return platform::allowed_cores();
    #[cfg(not(windows))]
    None
}

fn core_loads(previous: &[CoreTicks], now: &[CoreTicks]) -> Option<Vec<f32>> {
    if now.is_empty() || previous.len() != now.len() {
        return None;
    }
    Some(
        previous
            .iter()
            .zip(now)
            .map(|(before, after)| {
                let total = after.total.saturating_sub(before.total);
                let busy = after.busy.saturating_sub(before.busy).min(total);
                if total == 0 {
                    0.0
                } else {
                    busy as f32 * 100.0 / total as f32
                }
            })
            .collect(),
    )
}

#[cfg(any(test, target_os = "linux"))]
fn core_ticks_from_proc_stat(stat: &str) -> Option<Vec<CoreTicks>> {
    let cores: Vec<CoreTicks> = stat
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let id = fields.next()?.strip_prefix("cpu")?;
            if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }
            let ticks: Vec<u64> = fields
                .take(8)
                .map(|value| value.parse().ok())
                .collect::<Option<_>>()?;
            let total: u64 = ticks.iter().sum();
            let idle = ticks.get(3).copied().unwrap_or(0) + ticks.get(4).copied().unwrap_or(0);
            Some(CoreTicks {
                busy: total.saturating_sub(idle),
                total,
            })
        })
        .collect();
    (!cores.is_empty()).then_some(cores)
}

#[cfg(windows)]
mod platform {

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct ProcessorPerformance {
        idle: i64,
        kernel: i64,
        user: i64,
        _reserved: [i64; 2],
        _reserved2: u32,
    }

    const SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION: u32 = 8;

    const GROUP_PROCESSORS: usize = 64;

    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtQuerySystemInformation(
            class: u32,
            info: *mut std::ffi::c_void,
            length: u32,
            returned: *mut u32,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> isize;
        fn GetProcessAffinityMask(
            process: isize,
            process_mask: *mut usize,
            system_mask: *mut usize,
        ) -> i32;
    }

    pub(super) fn allowed_cores() -> Option<(u32, u32)> {
        let (mut process, mut system) = (0usize, 0usize);

        let read =
            unsafe { GetProcessAffinityMask(GetCurrentProcess(), &mut process, &mut system) };
        (read != 0 && process != 0 && system != 0)
            .then(|| (process.count_ones(), system.count_ones()))
    }

    pub(super) fn core_ticks() -> Option<Vec<super::CoreTicks>> {
        let mut entries = [ProcessorPerformance::default(); GROUP_PROCESSORS];
        let mut returned = 0u32;

        let status = unsafe {
            NtQuerySystemInformation(
                SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION,
                entries.as_mut_ptr().cast(),
                std::mem::size_of_val(&entries) as u32,
                &mut returned,
            )
        };
        if status != 0 {
            return None;
        }
        let count = returned as usize / std::mem::size_of::<ProcessorPerformance>();
        Some(
            entries[..count.min(GROUP_PROCESSORS)]
                .iter()
                .map(|entry| {
                    let total =
                        (entry.kernel.max(0) as u64).saturating_add(entry.user.max(0) as u64);
                    super::CoreTicks {
                        busy: total.saturating_sub(entry.idle.max(0) as u64),
                        total,
                    }
                })
                .collect(),
        )
    }
}

#[cfg(target_os = "linux")]
mod platform {
    pub(super) fn core_ticks() -> Option<Vec<super::CoreTicks>> {
        super::core_ticks_from_proc_stat(&std::fs::read_to_string("/proc/stat").ok()?)
    }
}

#[cfg(target_os = "macos")]
mod platform {

    unsafe extern "C" {
        fn mach_host_self() -> libc::mach_port_t;
        static mach_task_self_: libc::mach_port_t;
    }

    pub(super) fn core_ticks() -> Option<Vec<super::CoreTicks>> {
        static HOST: std::sync::OnceLock<libc::mach_port_t> = std::sync::OnceLock::new();

        let host = *HOST.get_or_init(|| unsafe { mach_host_self() });
        let mut cores: libc::natural_t = 0;
        let mut info: libc::processor_info_array_t = std::ptr::null_mut();
        let mut words: libc::mach_msg_type_number_t = 0;

        unsafe {
            if libc::host_processor_info(
                host,
                libc::PROCESSOR_CPU_LOAD_INFO,
                &mut cores,
                &mut info,
                &mut words,
            ) != libc::KERN_SUCCESS
                || info.is_null()
            {
                return None;
            }
            let ticks = std::slice::from_raw_parts(info, words as usize);
            let state = |core: &[libc::integer_t], index: libc::c_int| {
                u64::from(core[index as usize] as u32)
            };
            let loads = ticks
                .chunks_exact(libc::CPU_STATE_MAX as usize)
                .take(cores as usize)
                .map(|core| {
                    let busy = state(core, libc::CPU_STATE_USER)
                        + state(core, libc::CPU_STATE_SYSTEM)
                        + state(core, libc::CPU_STATE_NICE);
                    super::CoreTicks {
                        busy,
                        total: busy + state(core, libc::CPU_STATE_IDLE),
                    }
                })
                .collect();
            libc::vm_deallocate(
                mach_task_self_,
                info as libc::vm_address_t,
                words as usize * std::mem::size_of::<libc::integer_t>(),
            );
            Some(loads)
        }
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
mod platform {
    pub(super) fn core_ticks() -> Option<Vec<super::CoreTicks>> {
        None
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::{CoreTicks, core_loads, core_ticks_from_proc_stat};

    #[test]
    fn core_load_is_each_cores_busy_share_between_two_samples() {
        let before = [
            CoreTicks {
                busy: 100,
                total: 1_000,
            },
            CoreTicks {
                busy: 0,
                total: 1_000,
            },
        ];
        let after = [
            CoreTicks {
                busy: 175,
                total: 1_100,
            },
            CoreTicks {
                busy: 0,
                total: 1_100,
            },
        ];
        assert_eq!(core_loads(&before, &after), Some(vec![75.0, 0.0]));

        assert_eq!(core_loads(&before, &after[..1]), None);
    }

    #[test]
    fn proc_stat_reads_each_core_and_skips_the_machine_total() {
        let stat = "cpu  10 1 5 170 5 0 0 0 4 0\n\
                    cpu0 6 1 3 85 5 0 0 0 4 0\n\
                    cpu1 4 0 2 94 0 0 0 0 0 0\n\
                    intr 12 3\n";
        assert_eq!(
            core_ticks_from_proc_stat(stat),
            Some(vec![
                CoreTicks {
                    busy: 10,
                    total: 100
                },
                CoreTicks {
                    busy: 6,
                    total: 100
                },
            ])
        );
    }
}
