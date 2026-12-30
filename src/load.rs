//! How much of this computer is free at this moment: its processor, its memory and its strongest graphics card.

#[derive(Clone, Copy, Debug, Default)]
pub struct Load {
    /// The busy part of the processor, from 0 to 1.
    pub busy: f64,
    pub memory_mb: Option<u64>,
    pub graphics: Option<Graphics>,
}

#[derive(Clone, Copy, Debug)]
pub struct Graphics {
    pub free_mb: u64,
    /// The busy part of the card, from 0 to 1.
    pub busy: f64,
}

/// Looks again and again. The processor is measured between two looks.
#[derive(Default)]
pub struct Meter {
    last: Option<(u64, u64)>,
    #[cfg(windows)]
    card: Option<win::Card>,
    #[cfg(windows)]
    looked: bool,
}

impl Meter {
    pub fn look(&mut self) -> Load {
        let busy = match cfg!(target_os = "macos") {
            true => waiting_programs(),
            false => {
                let now = times();
                let last = std::mem::replace(&mut self.last, now);
                now.zip(last).map(|((idle, all), (i, a))| 1.0 - idle.saturating_sub(i) as f64 / all.saturating_sub(a).max(1) as f64)
            }
        };
        Load { busy: busy.unwrap_or(0.0).clamp(0.0, 1.0), memory_mb: free_memory_mb(), graphics: self.graphics() }
    }

    #[cfg(windows)]
    fn graphics(&mut self) -> Option<Graphics> {
        if !std::mem::replace(&mut self.looked, true) {
            self.card = win::Card::strongest();
        }
        self.card.as_ref()?.look()
    }

    #[cfg(not(windows))]
    fn graphics(&mut self) -> Option<Graphics> {
        amd().or_else(nvidia)
    }
}

/// The time the processor did nothing, and all its time.
#[cfg(windows)]
fn times() -> Option<(u64, u64)> {
    use windows_sys::Win32::{Foundation::FILETIME, System::Threading::GetSystemTimes};
    let [mut idle, mut kernel, mut user] = [FILETIME::default(); 3];
    let n = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    // SAFETY: three plain structs that the call fills. The kernel's time has the idle time in it.
    (unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } != 0).then(|| (n(idle), n(kernel) + n(user)))
}

#[cfg(not(windows))]
fn times() -> Option<(u64, u64)> {
    let all = std::fs::read_to_string("/proc/stat").ok()?;
    let n: Vec<u64> = all.lines().next()?.split_whitespace().skip(1).take(8).filter_map(|x| x.parse().ok()).collect();
    Some((n.get(3)? + n.get(4)?, n.iter().sum()))
}

/// macOS tells how many programs want the processor.
fn waiting_programs() -> Option<f64> {
    let o = std::process::Command::new("sysctl").args(["-n", "vm.loadavg"]).output().ok()?;
    let n: f64 = String::from_utf8_lossy(&o.stdout).split_whitespace().nth(1)?.replace(',', ".").parse().ok()?;
    Some(n / std::thread::available_parallelism().map_or(1, |n| n.get()) as f64)
}

/// Memory that programs can still get without slowing the computer down.
fn free_memory_mb() -> Option<u64> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        // SAFETY: the struct is plain data, and its length is set as the call asks.
        unsafe {
            let mut m: MEMORYSTATUSEX = std::mem::zeroed();
            m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
            // Windows also refuses memory when what it has promised to all programs is used up.
            (GlobalMemoryStatusEx(&mut m) != 0).then_some(m.ullAvailPhys.min(m.ullAvailPageFile) >> 20)
        }
    }
    #[cfg(target_os = "macos")]
    {
        let o = std::process::Command::new("vm_stat").output().ok()?;
        mac_free_mb(&String::from_utf8_lossy(&o.stdout))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let mem = std::fs::read_to_string("/proc/meminfo").ok()?;
        mem.lines().find(|l| l.starts_with("MemAvailable:"))?.split_whitespace().nth(1)?.parse::<u64>().ok().map(|kb| kb >> 10)
    }
}

#[cfg(any(target_os = "macos", test))]
fn mac_free_mb(said: &str) -> Option<u64> {
    let size: u64 = said.lines().next()?.split("page size of ").nth(1)?.split_whitespace().next()?.parse().ok()?;
    let pages = |k: &str| said.lines().find_map(|l| l.strip_prefix(k)?.trim().trim_end_matches('.').parse::<u64>().ok()).unwrap_or(0);
    Some((pages("Pages free:") + pages("Pages inactive:") + pages("Pages speculative:")) * size >> 20)
}

#[cfg(not(windows))]
fn amd() -> Option<Graphics> {
    let n = |dir: &std::path::Path, f: &str| std::fs::read_to_string(dir.join(f)).ok()?.trim().parse::<u64>().ok();
    std::fs::read_dir("/sys/class/drm").ok()?.flatten().map(|d| d.path().join("device"))
        .filter_map(|d| Some((n(&d, "mem_info_vram_total")?, n(&d, "mem_info_vram_used")?, n(&d, "gpu_busy_percent").unwrap_or(0)))).max()
        .filter(|(total, ..)| total >> 20 >= OWN_MEMORY_MB)
        .map(|(total, used, busy)| Graphics { free_mb: total.saturating_sub(used) >> 20, busy: busy as f64 / 100.0 })
}

#[cfg(not(windows))]
fn nvidia() -> Option<Graphics> {
    let o = std::process::Command::new("nvidia-smi").args(["--query-gpu=memory.free,utilization.gpu", "--format=csv,noheader,nounits"]).output().ok()?;
    let said = String::from_utf8_lossy(&o.stdout).into_owned();
    let (free, busy) = said.lines().next()?.split_once(',')?;
    Some(Graphics { free_mb: free.trim().parse().ok()?, busy: busy.trim().parse::<f64>().unwrap_or(0.0) / 100.0 })
}

/// Graphics with less memory of their own than this use the memory of the computer, which is counted already.
const OWN_MEMORY_MB: u64 = 1500;

#[cfg(windows)]
mod win {
    use super::{Graphics, OWN_MEMORY_MB};
    use windows_sys::Wdk::Graphics::Direct3D::*;
    use windows_sys::Win32::System::Performance::*;

    /// The counters of Windows for one card, which work with the cards of every maker.
    pub struct Card {
        total: u64,
        /// How the counters call the card.
        name: String,
        query: PDH_HQUERY,
        memory: PDH_HCOUNTER,
        engines: PDH_HCOUNTER,
    }

    // SAFETY: the handles belong to this card alone, and it is only used by one thread at a time.
    unsafe impl Send for Card {}

    impl Drop for Card {
        fn drop(&mut self) {
            // SAFETY: the handle was opened below and is closed once.
            unsafe { PdhCloseQuery(self.query) };
        }
    }

    impl Card {
        /// The card with the most memory of its own.
        pub fn strongest() -> Option<Card> {
            let mut list = [D3DKMT_ADAPTERINFO::default(); 16];
            let mut all = D3DKMT_ENUMADAPTERS2 { NumAdapters: list.len() as u32, pAdapters: list.as_mut_ptr() };
            // SAFETY: the list has room for the number of cards that is given, and every handle is closed again.
            let (total, luid) = unsafe {
                if D3DKMTEnumAdapters2(&mut all) != 0 {
                    return None;
                }
                list[..(all.NumAdapters as usize).min(list.len())].iter().filter_map(|a| {
                    let mut size = D3DKMT_SEGMENTSIZEINFO::default();
                    let mut ask = D3DKMT_QUERYADAPTERINFO { hAdapter: a.hAdapter, Type: KMTQAITYPE_GETSEGMENTSIZE,
                        pPrivateDriverData: (&raw mut size).cast(), PrivateDriverDataSize: size_of::<D3DKMT_SEGMENTSIZEINFO>() as u32 };
                    let ok = D3DKMTQueryAdapterInfo(&mut ask) == 0;
                    D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: a.hAdapter });
                    ok.then_some((size.DedicatedVideoMemorySize, a.AdapterLuid))
                }).max_by_key(|x| x.0)?
            };
            if total >> 20 < OWN_MEMORY_MB {
                return None;
            }
            let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
            let (mut query, mut memory, mut engines) = (Default::default(), Default::default(), Default::default());
            // SAFETY: the names end with a zero, and the query is closed when the card is dropped.
            unsafe {
                if PdhOpenQueryW(std::ptr::null(), 0, &mut query) != 0 {
                    return None;
                }
                let card = |memory, engines| Card { total, name: format!("luid_0x{:08x}_0x{:08x}_", luid.HighPart, luid.LowPart), query, memory, engines };
                if PdhAddEnglishCounterW(query, wide(r"\GPU Adapter Memory(*)\Dedicated Usage").as_ptr(), 0, &mut memory) != 0
                    || PdhAddEnglishCounterW(query, wide(r"\GPU Engine(*)\Utilization Percentage").as_ptr(), 0, &mut engines) != 0 {
                    drop(card(memory, engines));
                    return None;
                }
                Some(card(memory, engines))
            }
        }

        pub fn look(&self) -> Option<Graphics> {
            // SAFETY: the query is open as long as the card is there.
            if unsafe { PdhCollectQueryData(self.query) } != 0 {
                return None;
            }
            let used = self.sum(self.memory, "")?;
            // The first look has no time to compare with, so nothing is known to be busy yet.
            let busy = self.sum(self.engines, "engtype_3d").unwrap_or(0.0) / 100.0;
            Some(Graphics { free_mb: self.total.saturating_sub(used as u64) >> 20, busy: busy.min(1.0) })
        }

        fn sum(&self, counter: PDH_HCOUNTER, kind: &str) -> Option<f64> {
            let (mut size, mut n) = (0u32, 0u32);
            // SAFETY: the first call only tells the size. The room is of the item's own type, so it lies right in memory,
            // and the names that the items point to are in the same room.
            unsafe {
                if PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut n, std::ptr::null_mut()) != PDH_MORE_DATA {
                    return None;
                }
                let mut room: Vec<PDH_FMT_COUNTERVALUE_ITEM_W> = Vec::with_capacity(size as usize / size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>() + 1);
                if PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut n, room.as_mut_ptr()) != 0 {
                    return None;
                }
                let items = std::slice::from_raw_parts(room.as_ptr(), n as usize);
                Some(items.iter().filter(|i| i.FmtValue.CStatus == 0).filter(|i| {
                    let end = (0..).take_while(|k| *i.szName.add(*k) != 0).count();
                    let name = String::from_utf16_lossy(std::slice::from_raw_parts(i.szName, end)).to_ascii_lowercase();
                    name.contains(&self.name) && name.contains(kind)
                }).map(|i| i.FmtValue.Anonymous.doubleValue).sum())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_computer_says_how_free_it_is() {
        let mut m = Meter::default();
        m.look();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let l = m.look();
        println!("{l:?}");
        assert!((0.0..=1.0).contains(&l.busy) && l.memory_mb.is_some_and(|m| m > 50), "{l:?}");
    }

    #[test]
    fn a_mac_says_it_in_pages() {
        let said = "Mach Virtual Memory Statistics: (page size of 16384 bytes)\nPages free:                               10000.\nPages active:                            200000.\nPages inactive:                          190000.\nPages speculative:                         1000.\n";
        assert_eq!(mac_free_mb(said), Some(201_000 * 16384 >> 20));
    }
}
