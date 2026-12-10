mod bench;
mod canvas;
mod desktop;
mod input;
mod monitor;
mod preview;
mod renders;
mod scene;

mod settings;
mod tray;
mod ui;

use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, HWND},
    Security::{
        GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TokenIntegrityLevel,
        TOKEN_MANDATORY_LABEL, TOKEN_QUERY,
    },
    System::{
        LibraryLoader::GetModuleHandleW,
        Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
        Threading::{
            GetCurrentProcess, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW,
            PROCESS_QUERY_LIMITED_INFORMATION,
        },
    },
    UI::WindowsAndMessaging::*,
};

pub(super) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
pub(super) fn module() -> windows_sys::Win32::Foundation::HMODULE {
    unsafe { GetModuleHandleW(null()) }
}
pub(super) fn qpc() -> i64 {
    let mut time = 0;
    unsafe { QueryPerformanceCounter(&mut time) };
    time
}
pub(super) fn frequency() -> i64 {
    let mut value = 0;
    unsafe { QueryPerformanceFrequency(&mut value) };
    value
}

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CloseHandle(self.0) };
        }
    }
}

unsafe fn process_level(process: HANDLE) -> Option<u32> {
    let mut raw = null_mut();
    if process.is_null() || OpenProcessToken(process, TOKEN_QUERY, &mut raw) == 0 {
        return None;
    }
    let handle = Handle(raw);
    let mut data = [0usize; 64];
    let mut size = 0;
    if GetTokenInformation(
        handle.0,
        TokenIntegrityLevel,
        data.as_mut_ptr().cast(),
        std::mem::size_of_val(&data) as u32,
        &mut size,
    ) == 0
    {
        return None;
    }
    // The aligned buffer owns this SID until the end of the function.
    let sid = (*data.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid;
    let count = *GetSidSubAuthorityCount(sid);
    (count != 0).then(|| *GetSidSubAuthority(sid, u32::from(count - 1)))
}
pub(super) fn own_level() -> Option<u32> {
    unsafe { process_level(GetCurrentProcess()) }
}
pub(super) fn inspect(pid: u32, want_path: bool) -> (Option<u32>, Option<Vec<u16>>) {
    unsafe {
        let proc = Handle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid));
        let level = process_level(proc.0);
        let path = if want_path && !proc.0.is_null() {
            let mut path = vec![0; 32768];
            let mut len = path.len() as u32;
            if QueryFullProcessImageNameW(proc.0, 0, path.as_mut_ptr(), &mut len) != 0 {
                path.truncate(len as usize);
                Some(path)
            } else {
                None
            }
        } else {
            None
        };
        (level, path)
    }
}
pub(super) fn message(window: HWND, text: &str) {
    unsafe {
        MessageBoxW(
            window,
            wide(text).as_ptr(),
            wide("SOCD Desk").as_ptr(),
            MB_ICONWARNING | MB_OK,
        );
    }
}

pub fn run() -> i32 {
    let mut args = std::env::args_os().skip(1);
    match args.next() {
        None => ui::run(false),
        Some(arg) if arg == "--render-all" => args
            .next()
            .filter(|_| args.next().is_none())
            .map_or(2, |p| renders::run(std::path::Path::new(&p))),
        Some(arg) if arg == "--after-elevation" => args
            .next()
            .and_then(|p| p.to_str()?.parse().ok())
            .map_or(2, ui::after_parent),
        Some(arg) if arg == "--remove-startup" && args.next().is_none() => {
            i32::from(!unsafe { settings::set_startup(false) })
        }
        Some(arg) if arg == "--tray" && args.next().is_none() => ui::run(true),
        Some(arg) if arg == "--selftest" || arg == "--bench" => {
            let path = args
                .next()
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| "selftest.csv".into());
            if args.next().is_some() {
                return 2;
            }
            bench::run(&path, arg == "--bench")
        }
        Some(arg) if arg == "--input-monitor" => args
            .next()
            .and_then(|pid| pid.to_str()?.parse().ok())
            .filter(|_| args.next().is_none())
            .map_or(2, monitor::run),
        _ => 2,
    }
}
