//! Measures CPU time, wakeups and memory of processes over an interval:
//! usage [--budget <file>] <seconds> <pid>...
//! The numbers in the README come from this tool. With a budget it fails when a process uses more.

use std::ffi::c_int;
use std::time::Duration;

/// Index of each field in rusage_info_v4, counted in 64-bit words.
const USER_TIME: usize = 2;
const SYSTEM_TIME: usize = 3;
const IDLE_WAKEUPS: usize = 4;
const INTERRUPT_WAKEUPS: usize = 5;
const FOOTPRINT: usize = 9;
const RUSAGE_INFO_V4: c_int = 4;

#[repr(C)]
struct Timebase {
    numer: u32,
    denom: u32,
}

unsafe extern "C" {
    fn proc_pid_rusage(pid: c_int, flavor: c_int, buffer: *mut [u64; 64]) -> c_int;
    fn mach_timebase_info(info: *mut Timebase) -> c_int;
}

fn read(pid: c_int) -> Option<[u64; 64]> {
    let mut words = [0u64; 64];
    (unsafe { proc_pid_rusage(pid, RUSAGE_INFO_V4, &mut words) } == 0).then_some(words)
}

/// Reads the limits for CPU, wakeups and memory from lines such as "cpu_percent = 0.25".
fn limits(path: &str) -> [f64; 3] {
    let text = std::fs::read_to_string(path).expect("a budget file");
    ["cpu_percent", "wakeups_per_second", "memory_mb"].map(|key| {
        text.lines()
            .filter_map(|line| line.split_once('='))
            .find(|(name, _)| name.trim() == key)
            .and_then(|(_, value)| value.trim().parse().ok())
            .unwrap_or_else(|| panic!("no {key} in {path}"))
    })
}

fn main() {
    let mut args = std::env::args().skip(1).peekable();
    let budget = args.next_if(|arg| arg == "--budget").map(|_| {
        let path = args.next().expect("a budget file");
        limits(&path)
    });
    let seconds: f64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(60.0);
    let pids: Vec<c_int> = args.filter_map(|s| s.parse().ok()).collect();
    let mut timebase = Timebase { numer: 1, denom: 1 };
    unsafe { mach_timebase_info(&mut timebase) };
    // CPU times are counted in Mach ticks.
    let ms =
        |ticks: u64| ticks as f64 * f64::from(timebase.numer) / f64::from(timebase.denom) / 1e6;

    let before: Vec<_> = pids.iter().map(|pid| read(*pid)).collect();
    std::thread::sleep(Duration::from_secs_f64(seconds));
    let mut within = true;
    for (pid, start) in pids.iter().zip(before) {
        let (Some(a), Some(b)) = (start, read(*pid)) else {
            println!("pid {pid}: not running");
            within = false;
            continue;
        };
        let cpu = ms(b[USER_TIME] + b[SYSTEM_TIME]) - ms(a[USER_TIME] + a[SYSTEM_TIME]);
        // The kernel counts a wakeup that also woke an idle processor in both, so they are not added.
        let per_second = |field: usize| (b[field] - a[field]) as f64 / seconds;
        let used = [
            cpu / (seconds * 10.0),
            per_second(INTERRUPT_WAKEUPS),
            b[FOOTPRINT] as f64 / 1_048_576.0,
        ];
        println!(
            "pid {pid}: cpu {cpu:.1} ms in {seconds:.0} s = {:.3}% of one core, wakeups {:.1}/s ({:.1}/s from idle), footprint {:.1} MB",
            used[0],
            used[1],
            per_second(IDLE_WAKEUPS),
            used[2]
        );
        for (limit, (used, name)) in budget
            .into_iter()
            .flatten()
            .zip(used.into_iter().zip(["CPU", "wakeups", "memory"]))
        {
            if used > limit {
                println!("over the budget: {name} {used:.2}, limit {limit}");
                within = false;
            }
        }
    }
    if budget.is_some() && within {
        println!("within the budget");
    }
    std::process::exit(i32::from(budget.is_some() && !within));
}
