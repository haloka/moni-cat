//! 读处理器、内存和电量。每个平台一份，只读总体数值，不看具体程序。

#[cfg(any(windows, target_os = "macos"))]
use crate::vitals::Battery;
use crate::vitals::Reading;

/// 处理器占用要靠两次读数相减，所以得记住上一次。
#[derive(Debug, Default)]
pub struct Reader {
    last: Option<(u64, u64)>,
}

impl Reader {
    /// 建议每秒读一次。第一次读不出处理器占用。
    pub fn read(&mut self) -> Reading {
        let ticks = imp::cpu_ticks();
        let cpu = match (self.last, ticks) {
            (Some((busy0, all0)), Some((busy1, all1))) if all1 > all0 => {
                Some((busy1.saturating_sub(busy0) as f64 / (all1 - all0) as f64).clamp(0.0, 1.0))
            }
            _ => None,
        };
        self.last = ticks;
        Reading {
            cpu,
            memory: imp::memory(),
            battery: imp::battery(),
        }
    }
}

#[cfg(windows)]
mod imp {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows::Win32::System::Threading::GetSystemTimes;

    use super::Battery;

    /// （忙的时间，总时间）。
    pub fn cpu_ticks() -> Option<(u64, u64)> {
        let (mut idle, mut kernel, mut user) = Default::default();
        unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
        let n = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
        // 内核时间已经包含空闲时间。
        let all = n(kernel) + n(user);
        Some((all.saturating_sub(n(idle)), all))
    }

    pub fn memory() -> Option<f64> {
        let mut m = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        unsafe { GlobalMemoryStatusEx(&mut m) }.ok()?;
        Some(f64::from(m.dwMemoryLoad) / 100.0)
    }

    pub fn battery() -> Option<Battery> {
        const NO_BATTERY: u8 = 128;
        const UNKNOWN: u8 = 255;
        let mut s = SYSTEM_POWER_STATUS::default();
        unsafe { GetSystemPowerStatus(&mut s) }.ok()?;
        let missing = s.BatteryFlag == UNKNOWN || s.BatteryFlag & NO_BATTERY != 0;
        (!missing && s.BatteryLifePercent <= 100).then(|| Battery {
            level: f64::from(s.BatteryLifePercent) / 100.0,
            charging: s.ACLineStatus == 1,
        })
    }
}

/// 字段位置和常量对照苹果公开的 XNU 头文件核对过。处理器和内存在 GitHub 的云端 Mac 上读到过
/// 合理的数值；那台机器没有电池，电量还没验证。
#[cfg(target_os = "macos")]
mod imp {
    use std::ffi::{CStr, c_char, c_int, c_uint, c_void};
    use std::sync::OnceLock;

    use super::Battery;

    type Ref = *const c_void;

    unsafe extern "C" {
        fn mach_host_self() -> c_uint;
        fn host_statistics(host: c_uint, kind: c_int, out: *mut c_int, len: *mut c_uint) -> c_int;
        fn host_statistics64(host: c_uint, kind: c_int, out: *mut c_int, len: *mut c_uint)
        -> c_int;
        fn sysctlbyname(
            name: *const c_char,
            old: *mut c_void,
            old_len: *mut usize,
            new: *mut c_void,
            new_len: usize,
        ) -> c_int;
        static vm_kernel_page_size: usize;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(v: Ref);
        fn CFArrayGetCount(a: Ref) -> isize;
        fn CFArrayGetValueAtIndex(a: Ref, i: isize) -> Ref;
        fn CFDictionaryGetValue(d: Ref, key: Ref) -> Ref;
        fn CFStringCreateWithCString(alloc: Ref, s: *const c_char, encoding: u32) -> Ref;
        fn CFNumberGetValue(n: Ref, kind: isize, out: *mut c_void) -> u8;
        fn CFEqual(a: Ref, b: Ref) -> u8;
    }

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOPSCopyPowerSourcesInfo() -> Ref;
        fn IOPSCopyPowerSourcesList(info: Ref) -> Ref;
        fn IOPSGetPowerSourceDescription(info: Ref, source: Ref) -> Ref;
    }

    const HOST_CPU_LOAD_INFO: c_int = 3;
    const HOST_VM_INFO64: c_int = 4;
    const UTF8: u32 = 0x0800_0100;
    const CF_NUMBER_F64: isize = 13;

    /// 每调用一次 `mach_host_self` 就多占一份端口引用，所以只取一次。
    fn host() -> c_uint {
        static HOST: OnceLock<c_uint> = OnceLock::new();
        *HOST.get_or_init(|| unsafe { mach_host_self() })
    }

    pub fn cpu_ticks() -> Option<(u64, u64)> {
        // 用户、系统、空闲、低优先级。
        let mut t = [0u32; 4];
        let mut len = 4;
        let ok =
            unsafe { host_statistics(host(), HOST_CPU_LOAD_INFO, t.as_mut_ptr().cast(), &mut len) };
        let all = t.iter().map(|&v| u64::from(v)).sum::<u64>();
        (ok == 0).then(|| (all - u64::from(t[2]), all))
    }

    /// `vm_statistics64` 按 32 位整数看的前 38 个。
    type VmStats = [u32; 38];

    /// 用掉的页数，和“活动监视器”的“已使用内存”同一个算法：程序自己的 + 系统固定的 + 压缩过的。
    ///
    /// 不能用“活跃”页：不活跃的页里也有程序的数据，会少算一大截。
    fn used_pages(v: &VmStats) -> u64 {
        const WIRED: usize = 3;
        const PURGEABLE: usize = 22;
        const COMPRESSED: usize = 32;
        const INTERNAL: usize = 35;
        let n = |i: usize| u64::from(v[i]);
        n(INTERNAL).saturating_sub(n(PURGEABLE)) + n(WIRED) + n(COMPRESSED)
    }

    pub fn memory() -> Option<f64> {
        let mut v: VmStats = [0; 38];
        let mut len = v.len() as c_uint;
        let ok =
            unsafe { host_statistics64(host(), HOST_VM_INFO64, v.as_mut_ptr().cast(), &mut len) };
        let mut total = 0u64;
        let mut size = size_of::<u64>();
        let got = unsafe {
            sysctlbyname(
                c"hw.memsize".as_ptr(),
                (&raw mut total).cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        if ok != 0 || got != 0 || total == 0 {
            return None;
        }
        let used = used_pages(&v) * unsafe { vm_kernel_page_size } as u64;
        Some((used as f64 / total as f64).min(1.0))
    }

    /// 用完自动释放的系统对象。
    struct Owned(Ref);

    impl Owned {
        fn new(v: Ref) -> Option<Self> {
            (!v.is_null()).then_some(Self(v))
        }

        fn text(s: &CStr) -> Option<Self> {
            Self::new(unsafe { CFStringCreateWithCString(std::ptr::null(), s.as_ptr(), UTF8) })
        }
    }

    impl Drop for Owned {
        fn drop(&mut self) {
            unsafe { CFRelease(self.0) };
        }
    }

    pub fn battery() -> Option<Battery> {
        let info = Owned::new(unsafe { IOPSCopyPowerSourcesInfo() })?;
        let list = Owned::new(unsafe { IOPSCopyPowerSourcesList(info.0) })?;
        if unsafe { CFArrayGetCount(list.0) } < 1 {
            return None;
        }
        let first = unsafe { CFArrayGetValueAtIndex(list.0, 0) };
        let about = unsafe { IOPSGetPowerSourceDescription(info.0, first) };
        if about.is_null() {
            return None;
        }
        let get = |key: &CStr| {
            let key = Owned::text(key)?;
            let v = unsafe { CFDictionaryGetValue(about, key.0) };
            (!v.is_null()).then_some(v)
        };
        let number = |key: &CStr| {
            let mut out = 0.0f64;
            let v = get(key)?;
            (unsafe { CFNumberGetValue(v, CF_NUMBER_F64, (&raw mut out).cast()) } != 0)
                .then_some(out)
        };
        let most = number(c"Max Capacity")?;
        let plugged = unsafe { CFEqual(get(c"Power Source State")?, Owned::text(c"AC Power")?.0) };
        (most > 0.0).then_some(Battery {
            level: (number(c"Current Capacity")? / most).clamp(0.0, 1.0),
            charging: plugged != 0,
        })
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod imp {
    use crate::vitals::Battery;

    pub fn cpu_ticks() -> Option<(u64, u64)> {
        None
    }

    pub fn memory() -> Option<f64> {
        None
    }

    pub fn battery() -> Option<Battery> {
        None
    }
}

#[cfg(all(test, any(windows, target_os = "macos")))]
mod tests {
    use super::*;

    #[test]
    fn reads_sensible_numbers_from_this_machine() {
        let mut r = Reader::default();
        assert_eq!(r.read().cpu, None);
        // 让处理器有点事做，直到读数更新：查得太勤时 macOS 会给旧数据，最长将近一秒。
        let start = std::time::Instant::now();
        let mut now = Reading::default();
        while now.cpu.is_none_or(|v| v <= 0.0) && start.elapsed().as_secs() < 3 {
            let round = std::time::Instant::now();
            let mut n = 0u64;
            while round.elapsed().as_millis() < 300 {
                n = std::hint::black_box(n + 1);
            }
            now = r.read();
        }
        assert!(now.cpu.is_some_and(|v| v > 0.0 && v <= 1.0), "{now:?}");
        assert!(now.memory.is_some_and(|v| v > 0.02 && v <= 1.0), "{now:?}");
        if let Some(b) = now.battery {
            assert!((0.0..=1.0).contains(&b.level));
        }
    }
}
