//! Opens EngineX with its window. A program of the terminal would show a black window first, so Windows starts this one,
//! which starts `enginex window` beside it and ends. Everything else is in `enginex`.
#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    let Some(program) = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join(if cfg!(windows) { "enginex.exe" } else { "enginex" }))) else { return };
    let mut c = std::process::Command::new(program);
    c.arg("window").stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    }
    let _ = c.spawn();
}
