//! Readings of the whole Mac: processor, graphics, memory, disk, network, and what each app uses.
//! Nothing here runs by itself. A Sampler reads when it is asked, and needs no permission.

use std::collections::HashMap;
use std::ffi::{CStr, c_char, c_void};
use std::mem::size_of;
use std::sync::Arc;
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::{
    NSArray, NSDictionary, NSNumber, NSString, NSURL,
    NSURLVolumeAvailableCapacityForImportantUsageKey, NSURLVolumeTotalCapacityKey,
};

use crate::objc::ns;

/// Asking for the free space takes longer than the rest, and it hardly changes.
const DISK_AGE: Duration = Duration::from_secs(30);
/// PROC_UID_ONLY from sys/proc_info.h.
const PROCESSES_OF_USER: u32 = 4;

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOServiceMatching(name: *const c_char) -> *mut c_void;
    /// Releases the matching dictionary.
    fn IOServiceGetMatchingService(port: u32, matching: *mut c_void) -> u32;
    fn IORegistryEntryCreateCFProperty(
        entry: u32,
        key: &NSString,
        allocator: *const c_void,
        options: u32,
    ) -> *mut AnyObject;
    fn IOObjectRelease(object: u32) -> i32;
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pressure {
    Normal,
    Warning,
    Critical,
}

#[derive(Clone, PartialEq, Debug)]
pub struct AppUse {
    pub name: Arc<str>,
    /// Path of the app bundle. None for a program that is not part of an app.
    pub bundle: Option<Arc<str>>,
    /// Share of the whole processor since the reading before.
    pub cpu: f64,
    /// Bytes.
    pub memory: u64,
}

/// Shares go from 0 to 1. What compares two readings is None in the first one.
#[derive(Clone, PartialEq, Debug)]
pub struct Reading {
    pub cores: u32,
    pub cpu: Option<f64>,
    /// None on a Mac that does not report it.
    pub gpu: Option<f64>,
    pub memory_used: u64,
    pub memory_total: u64,
    pub pressure: Pressure,
    pub disk_free: u64,
    pub disk_total: u64,
    /// Bytes per second received and sent.
    pub network: Option<(f64, f64)>,
    /// Seconds since the Mac started.
    pub uptime: f64,
    /// Everything this user runs, in no order. Empty in the first reading.
    pub apps: Vec<AppUse>,
}

struct Process {
    /// Tells a process from a later one with the same number.
    started: u64,
    /// Processor time in ticks of the Mac's clock.
    cpu: u64,
    name: Arc<str>,
    bundle: Option<Arc<str>>,
}

pub struct Sampler {
    host: u32,
    /// The graphics processor in the I/O registry, or zero.
    gpu: u32,
    seconds_per_tick: f64,
    read_at: Option<Instant>,
    cpu: [u32; 4],
    network: HashMap<u16, (u64, u64)>,
    processes: HashMap<i32, Process>,
    disk: Option<(Instant, u64, u64)>,
}

impl Sampler {
    // libc points to another crate for the clock and the host port, which are all this needs of it.
    #[allow(deprecated)]
    pub fn new() -> Sampler {
        let mut base = libc::mach_timebase_info { numer: 1, denom: 1 };
        // SAFETY: plain system calls. IOServiceGetMatchingService takes over the dictionary.
        let (host, gpu) = unsafe {
            libc::mach_timebase_info(&mut base);
            let matching = IOServiceMatching(c"IOAccelerator".as_ptr());
            (
                libc::mach_host_self(),
                IOServiceGetMatchingService(0, matching),
            )
        };
        Sampler {
            host,
            gpu,
            seconds_per_tick: f64::from(base.numer) / f64::from(base.denom) / 1e9,
            read_at: None,
            cpu: [0; 4],
            network: HashMap::new(),
            processes: HashMap::new(),
            disk: None,
        }
    }

    pub fn read(&mut self) -> Reading {
        let now = Instant::now();
        let since = self.read_at.replace(now).map(|t| (now - t).as_secs_f64());
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get() as u32);
        let cpu = self.read_cpu();
        let network = self.read_network();
        let (disk_free, disk_total) = self.read_disk(now);
        let apps = self.read_apps(since.map(|seconds| seconds * f64::from(cores)));
        Reading {
            cores,
            cpu: since.and(cpu),
            gpu: self.read_gpu(),
            memory_used: self.memory_used(),
            memory_total: system_value(c"hw.memsize").unwrap_or(0),
            pressure: match system_value::<i32>(c"kern.memorystatus_vm_pressure_level") {
                Some(2) => Pressure::Warning,
                Some(4) => Pressure::Critical,
                _ => Pressure::Normal,
            },
            disk_free,
            disk_total,
            network: since.map(|s| (network.0 as f64 / s, network.1 as f64 / s)),
            uptime: system_value::<libc::timeval>(c"kern.boottime")
                .map_or(0.0, |boot| crate::app::now() - boot.tv_sec as f64),
            apps,
        }
    }

    /// Share of the time since the last call in which the processor was busy.
    fn read_cpu(&mut self) -> Option<f64> {
        let mut ticks = [0u32; 4];
        let mut count = ticks.len() as u32;
        // SAFETY: the buffer has the size that count tells.
        let result = unsafe {
            libc::host_statistics64(
                self.host,
                libc::HOST_CPU_LOAD_INFO,
                ticks.as_mut_ptr().cast(),
                &mut count,
            )
        };
        let before = std::mem::replace(&mut self.cpu, ticks);
        (result == 0).then(|| busy_share(before, ticks)).flatten()
    }

    fn read_gpu(&self) -> Option<f64> {
        if self.gpu == 0 {
            return None;
        }
        // SAFETY: the function returns an object that the caller owns, or null.
        let found = unsafe {
            Retained::from_raw(IORegistryEntryCreateCFProperty(
                self.gpu,
                &ns("PerformanceStatistics"),
                std::ptr::null(),
                0,
            ))
        }?;
        let found = found.downcast::<NSDictionary>().ok()?;
        let percent = found.objectForKey(&ns("Device Utilization %"))?;
        let percent = percent.downcast::<NSNumber>().ok()?.as_f64();
        Some((percent / 100.0).clamp(0.0, 1.0))
    }

    /// Bytes in use, added up the way Activity Monitor does it.
    fn memory_used(&self) -> u64 {
        // SAFETY: all zeros is a valid value, and count tells the size of the buffer.
        let pages = unsafe {
            let mut pages: libc::vm_statistics64 = std::mem::zeroed();
            let mut count = (size_of::<libc::vm_statistics64>() / size_of::<i32>()) as u32;
            let buffer = (&raw mut pages).cast();
            libc::host_statistics64(self.host, libc::HOST_VM_INFO64, buffer, &mut count);
            pages
        };
        let used = u64::from(pages.internal_page_count)
            .saturating_sub(u64::from(pages.purgeable_count))
            + u64::from(pages.wire_count)
            + u64::from(pages.compressor_page_count);
        used * system_value::<u64>(c"hw.pagesize").unwrap_or(16_384)
    }

    /// Free and total bytes of the startup disk. Free includes what macOS would clear away.
    fn read_disk(&mut self, now: Instant) -> (u64, u64) {
        if let Some((read_at, free, total)) = self.disk
            && now - read_at < DISK_AGE
        {
            return (free, total);
        }
        let (free_key, total_key) = unsafe {
            (
                NSURLVolumeAvailableCapacityForImportantUsageKey,
                NSURLVolumeTotalCapacityKey,
            )
        };
        let url = NSURL::fileURLWithPath(&ns("/System/Volumes/Data"));
        let keys = NSArray::from_slice(&[free_key, total_key]);
        let found = url.resourceValuesForKeys_error(&keys);
        let bytes = |key: &NSString| {
            let value = found.as_deref().ok()?.objectForKey(key)?;
            Some(value.downcast::<NSNumber>().ok()?.as_u64())
        };
        let (free, total) = (bytes(free_key).unwrap_or(0), bytes(total_key).unwrap_or(0));
        self.disk = Some((now, free, total));
        (free, total)
    }

    /// Bytes received and sent since the last call.
    fn read_network(&mut self) -> (u64, u64) {
        let mut now = HashMap::new();
        let (mut received, mut sent) = (0, 0);
        for (index, bytes) in interfaces() {
            // An interface that just appeared brings the total of its whole life along.
            if let Some(before) = self.network.get(&index) {
                received += bytes.0.saturating_sub(before.0);
                sent += bytes.1.saturating_sub(before.1);
            }
            now.insert(index, bytes);
        }
        self.network = now;
        (received, sent)
    }

    /// What each app used of the given seconds of processor time. Helpers count towards their app.
    fn read_apps(&mut self, seconds: Option<f64>) -> Vec<AppUse> {
        let mut before = std::mem::take(&mut self.processes);
        let mut apps: HashMap<Arc<str>, AppUse> = HashMap::new();
        for pid in processes_of_user() {
            let Some(usage) = usage(pid) else { continue };
            let cpu = usage.ri_user_time + usage.ri_system_time;
            let known = before
                .remove(&pid)
                .filter(|p| p.started == usage.ri_proc_start_abstime);
            // All that a new process used, it used since the last reading.
            let ticks = cpu.saturating_sub(known.as_ref().map_or(0, |p| p.cpu));
            let process = match known {
                Some(process) => Process { cpu, ..process },
                None => {
                    let path = path_of(pid);
                    let (name, bundle) = split_path(&path);
                    Process {
                        started: usage.ri_proc_start_abstime,
                        cpu,
                        name: name.into(),
                        bundle: bundle.map(Arc::from),
                    }
                }
            };
            if let Some(seconds) = seconds {
                let key = process.bundle.as_ref().unwrap_or(&process.name);
                let app = apps.entry(key.clone()).or_insert_with(|| AppUse {
                    name: process.name.clone(),
                    bundle: process.bundle.clone(),
                    cpu: 0.0,
                    memory: 0,
                });
                app.cpu += ticks as f64 * self.seconds_per_tick / seconds.max(0.001);
                app.memory += usage.ri_phys_footprint;
            }
            self.processes.insert(pid, process);
        }
        apps.into_values().collect()
    }
}

impl Drop for Sampler {
    fn drop(&mut self) {
        if self.gpu != 0 {
            unsafe { IOObjectRelease(self.gpu) };
        }
    }
}

/// Busy share between two counts of user, system, idle and nice ticks. The counters wrap around.
fn busy_share(before: [u32; 4], now: [u32; 4]) -> Option<f64> {
    let spent: [f64; 4] = std::array::from_fn(|i| f64::from(now[i].wrapping_sub(before[i])));
    let total: f64 = spent.iter().sum();
    (total > 0.0).then(|| (total - spent[2]) / total)
}

/// A value of the kernel that has a fixed size.
fn system_value<T: Copy>(name: &CStr) -> Option<T> {
    let mut value = std::mem::MaybeUninit::<T>::uninit();
    let mut size = size_of::<T>();
    // SAFETY: the value is read only when the kernel filled all of it.
    unsafe {
        let buffer = value.as_mut_ptr().cast();
        let result = libc::sysctlbyname(name.as_ptr(), buffer, &mut size, std::ptr::null_mut(), 0);
        (result == 0 && size == size_of::<T>()).then(|| value.assume_init())
    }
}

/// Bytes received and sent by each network adapter. A VPN runs over one of these, so counting it
/// too would count its traffic twice.
fn interfaces() -> Vec<(u16, (u64, u64))> {
    let mut query = [libc::CTL_NET, libc::PF_ROUTE, 0, 0, libc::NET_RT_IFLIST2, 0];
    let mut size = 0;
    let mut call = |buffer: *mut c_void, size: &mut usize| unsafe {
        libc::sysctl(
            query.as_mut_ptr(),
            query.len() as u32,
            buffer,
            size,
            std::ptr::null_mut(),
            0,
        )
    };
    if call(std::ptr::null_mut(), &mut size) != 0 {
        return Vec::new();
    }
    let mut buffer = vec![0u8; size];
    if call(buffer.as_mut_ptr().cast(), &mut size) != 0 {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut rest = &buffer[..size.min(buffer.len())];
    // Every message begins with its length and has its type in the fourth byte.
    while let [a, b, _, kind, ..] = *rest {
        let length = usize::from(u16::from_ne_bytes([a, b]));
        if length == 0 || length > rest.len() {
            break;
        }
        if i32::from(kind) == libc::RTM_IFINFO2 && length >= size_of::<libc::if_msghdr2>() {
            // SAFETY: the message is long enough, and the struct holds only numbers.
            let info = unsafe { rest.as_ptr().cast::<libc::if_msghdr2>().read_unaligned() };
            let data = info.ifm_data;
            if is_adapter(info.ifm_index) {
                found.push((info.ifm_index, (data.ifi_ibytes, data.ifi_obytes)));
            }
        }
        rest = &rest[length..];
    }
    found
}

/// Wi-Fi and Ethernet adapters are called en0, en1 and so on.
fn is_adapter(index: u16) -> bool {
    let mut name = [0u8; libc::IF_NAMESIZE];
    let named = unsafe { libc::if_indextoname(index.into(), name.as_mut_ptr().cast()) };
    !named.is_null() && name.starts_with(b"en")
}

fn processes_of_user() -> Vec<i32> {
    let list = |buffer: *mut c_void, bytes: usize| unsafe {
        libc::proc_listpids(PROCESSES_OF_USER, libc::getuid(), buffer, bytes as i32)
    };
    let bytes = list(std::ptr::null_mut(), 0).max(0) as usize;
    let mut pids = vec![0i32; bytes / size_of::<i32>()];
    let bytes = list(pids.as_mut_ptr().cast(), bytes).max(0) as usize;
    pids.truncate(bytes / size_of::<i32>());
    pids.retain(|pid| *pid > 0);
    pids
}

fn usage(pid: i32) -> Option<libc::rusage_info_v4> {
    // SAFETY: all zeros is a valid value, and the flavor names the struct.
    unsafe {
        let mut usage: libc::rusage_info_v4 = std::mem::zeroed();
        let buffer = (&raw mut usage).cast();
        (libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V4, buffer) == 0).then_some(usage)
    }
}

fn path_of(pid: i32) -> String {
    let mut path = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let length = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), path.len() as u32) };
    path.truncate(length.max(0) as usize);
    String::from_utf8_lossy(&path).into_owned()
}

/// Name to show for a program, and the bundle of the app it belongs to.
fn split_path(path: &str) -> (&str, Option<&str>) {
    if let Some(end) = path.find(".app/") {
        let bundle = &path[..end + 4];
        let name = path[..end].rsplit('/').next().unwrap_or(bundle);
        return (name, Some(bundle));
    }
    // Some tools install each version as a file that is named after its number.
    let name = path
        .rsplit('/')
        .find(|part| part.starts_with(|c: char| c.is_alphabetic()) && *part != "versions")
        .unwrap_or("Unknown");
    (name.strip_prefix("com.apple.").unwrap_or(name), None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_this_mac() {
        let mut sampler = Sampler::new();
        let first = sampler.read();
        assert_eq!((first.cpu, first.network), (None, None));
        assert!(first.apps.is_empty());
        // Keeps one core busy, which has to show up under the name of this test program.
        let until = Instant::now() + Duration::from_millis(300);
        let mut n = 0u64;
        while Instant::now() < until {
            n = std::hint::black_box(n + 1);
        }
        let reading = sampler.read();
        let cores = f64::from(reading.cores);
        assert!(reading.cpu.is_some_and(|cpu| (0.0..=1.0).contains(&cpu)));
        assert!(reading.gpu.is_none_or(|gpu| (0.0..=1.0).contains(&gpu)));
        assert!(reading.memory_used > 0 && reading.memory_used < reading.memory_total);
        assert!(reading.disk_free > 0 && reading.disk_free < reading.disk_total);
        assert!(
            reading
                .network
                .is_some_and(|(down, up)| down >= 0.0 && up >= 0.0)
        );
        assert!(reading.uptime > 0.0);
        let this = path_of(std::process::id() as i32);
        let name = split_path(&this).0;
        let mine = reading.apps.iter().find(|app| &*app.name == name).unwrap();
        assert!(mine.cpu * cores > 0.5, "{} of a core", mine.cpu * cores);
        assert!(mine.memory > 0);
    }

    #[test]
    fn counts_ticks_across_a_wrap() {
        let before = [u32::MAX - 9, 100, 200, 0];
        assert_eq!(busy_share(before, [10, 110, 270, 0]), Some(0.3));
        assert_eq!(busy_share(before, before), None);
    }

    #[test]
    fn names_programs_after_their_app() {
        let chrome = "/Applications/Google Chrome.app";
        let helper = format!("{chrome}/Contents/Frameworks/X/Helpers/Helper.app/Contents/MacOS/H");
        assert_eq!(split_path(&helper), ("Google Chrome", Some(chrome)));
        for (path, name) in [
            ("/opt/homebrew/bin/node", "node"),
            ("/usr/bin/python3.9", "python3.9"),
            ("/Users/a/.local/share/claude/versions/2.1.34", "claude"),
            (
                "/System/Library/X.xpc/Contents/MacOS/com.apple.WebKit.WebContent",
                "WebKit.WebContent",
            ),
            ("", "Unknown"),
        ] {
            assert_eq!(split_path(path), (name, None));
        }
    }
}
