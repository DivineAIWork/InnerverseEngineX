//! This computer: its name, where EngineX keeps its files, how much it can do at once, and how programs are ended.

use std::path::PathBuf;

pub fn name() -> String {
    let said = |cmd: &str, args: &[&str]| {
        std::process::Command::new(cmd).args(args).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|s| !s.is_empty())
    };
    std::env::var("COMPUTERNAME").ok().filter(|s| !s.is_empty())
        .or_else(|| cfg!(target_os = "macos").then(|| said("scutil", &["--get", "ComputerName"])).flatten())
        .or_else(|| said("hostname", &[]))
        .unwrap_or_else(|| "Computer".into())
}

pub fn system() -> &'static str {
    match std::env::consts::OS {
        "windows" => "Windows",
        "macos" => "macOS",
        "linux" => "Linux",
        other => other,
    }
}

/// A file in the folder of the program itself, also when it was started through a link to it.
pub fn beside(name: &str) -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    let program = program.canonicalize().unwrap_or(program);
    let here = program.parent()?.join(name);
    // In a Mac app only programs lie beside the program. Everything else is in Resources.
    let resources = program.parent()?.parent()?.join("Resources").join(name);
    Some(if !here.is_file() && resources.is_file() { resources } else { here })
}

/// Where the connection and the finished scenes are kept.
pub fn folder() -> PathBuf {
    let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(d) = var("ENGINEX_DIR") {
        return d;
    }
    let home = var("HOME").unwrap_or_else(std::env::temp_dir);
    match std::env::consts::OS {
        "windows" => var("LOCALAPPDATA").unwrap_or_else(std::env::temp_dir).join("EngineX"),
        "macos" => home.join("Library/Application Support/EngineX"),
        _ => var("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share")).join("enginex"),
    }
}

/// The name of the processor.
pub fn processor() -> Option<String> {
    #[cfg(windows)]
    let name = {
        use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let (key, value) = (wide(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0"), wide("ProcessorNameString"));
        let (mut out, mut size) = ([0u16; 128], 256u32);
        // SAFETY: both names end with a zero, and `size` is the room in `out` in bytes.
        let r = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, key.as_ptr(), value.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), out.as_mut_ptr().cast(), &mut size) };
        (r == 0).then(|| String::from_utf16_lossy(&out[..out.iter().position(|c| *c == 0).unwrap_or(0)]))
    };
    #[cfg(target_os = "macos")]
    let name = std::process::Command::new("sysctl").args(["-n", "machdep.cpu.brand_string"]).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
    #[cfg(not(any(windows, target_os = "macos")))]
    let name = std::fs::read_to_string("/proc/cpuinfo").ok().and_then(|c| c.lines().find(|l| l.starts_with("model name")).and_then(|l| l.split_once(':')).map(|(_, n)| n.to_string()));
    name.map(|n| n.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|n| !n.is_empty())
}

/// Free space where EngineX keeps its files.
pub fn free_disk_mb(folder: &std::path::Path) -> Option<u64> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let path: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
        let mut free = 0u64;
        // SAFETY: the path ends with a zero, and the two answers that are not wanted may be null.
        let ok = unsafe { windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(path.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
        (ok != 0).then_some(free >> 20)
    }
    #[cfg(not(windows))]
    {
        let o = std::process::Command::new("df").arg("-Pk").arg(folder).output().ok()?;
        String::from_utf8_lossy(&o.stdout).lines().nth(1)?.split_whitespace().nth(3)?.parse::<u64>().ok().map(|kb| kb >> 10)
    }
}

pub fn memory_mb() -> Option<u64> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        // SAFETY: the struct is plain data, and its length is set as the call asks.
        unsafe {
            let mut m: MEMORYSTATUSEX = std::mem::zeroed();
            m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
            (GlobalMemoryStatusEx(&mut m) != 0).then_some(m.ullTotalPhys >> 20)
        }
    }
    #[cfg(target_os = "macos")]
    {
        let o = std::process::Command::new("sysctl").args(["-n", "hw.memsize"]).output().ok()?;
        String::from_utf8_lossy(&o.stdout).trim().parse::<u64>().ok().map(|b| b >> 20)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let mem = std::fs::read_to_string("/proc/meminfo").ok()?;
        mem.lines().find(|l| l.starts_with("MemTotal:"))?.split_whitespace().nth(1)?.parse::<u64>().ok().map(|kb| kb >> 10)
    }
}

/// How many scenes are drawn at once. The person goes on working on this computer, so it never takes all of it.
pub fn scenes_at_once() -> usize {
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get());
    let by_memory = memory_mb().map_or(1, |mb| mb as usize / 6000);
    (threads / 6).min(by_memory).clamp(1, 4)
}

/// Everything that is started from here ends with EngineX, also when its window is simply closed.
pub fn end_together() {
    #[cfg(windows)]
    // SAFETY: plain calls with a zeroed struct of the documented type. The handle is left open on purpose: Windows
    // closes it when EngineX ends, and that is what ends the browsers.
    unsafe {
        use windows_sys::Win32::System::JobObjects::*;
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const info).cast(), size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32);
        AssignProcessToJobObject(job, GetCurrentProcess());
    }
}

/// A program that runs below the person's own programs, without a window of its own.
pub fn quietly(cmd: &mut tokio::process::Command) -> &mut tokio::process::Command {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW};
        cmd.creation_flags(BELOW_NORMAL_PRIORITY_CLASS | CREATE_NO_WINDOW);
    }
    cmd
}

/// Ends the renderer and the browsers it opened, when it is still running as this is dropped.
pub struct Running(pub Option<u32>);

impl Drop for Running {
    fn drop(&mut self) {
        let Some(pid) = self.0 else { return };
        let pid = pid.to_string();
        let (cmd, args): (&str, [&str; 4]) = if cfg!(windows) { ("taskkill", ["/T", "/F", "/PID", &pid]) } else { ("kill", ["-s", "TERM", "--", &pid]) };
        let _ = std::process::Command::new(cmd).args(args).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
    }
}

/// Opens a page in the person's own browser. Nothing happens when that is not possible; the address is on the screen too.
pub fn open_page(url: &str) {
    let mut c = match std::env::consts::OS {
        "windows" => {
            let mut c = std::process::Command::new("rundll32");
            c.arg("url.dll,FileProtocolHandler");
            c
        }
        "macos" => std::process::Command::new("open"),
        _ => std::process::Command::new("xdg-open"),
    };
    let _ = c.arg(url).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
}
