use super::{layout::*, wide};
use crate::config::{Config, MAX_FILE};
use std::{
    fs::{self, OpenOptions},
    io::{self, Read, Write},
    mem::size_of,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    ptr::null_mut,
    time::{SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{
    Foundation::*,
    Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH},
    System::{Com::CoTaskMemFree, Registry::*},
    UI::{
        Controls::{Dialogs::*, *},
        Input::KeyboardAndMouse::*,
        Shell::*,
        WindowsAndMessaging::*,
    },
};

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE: &str = "SOCD Desk";
fn path_units(p: &Path) -> Vec<u16> {
    p.as_os_str().encode_wide().chain([0]).collect()
}

pub enum Loaded {
    Good(Config),
    Recovered,
    Blocked,
}

pub fn load(path: &Path) -> Loaded {
    let file = match fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Loaded::Good(Config::default()),
        Err(_) => return Loaded::Blocked,
    };
    let mut bytes = Vec::new();
    if file.take(MAX_FILE + 1).read_to_end(&mut bytes).is_err() {
        return Loaded::Blocked;
    }
    if let Some(cfg) = Config::decode(&bytes) {
        return Loaded::Good(cfg);
    }
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    if fs::rename(
        path,
        path.with_file_name(format!("settings.invalid-{timestamp}.ini")),
    )
    .is_ok()
    {
        Loaded::Recovered
    } else {
        Loaded::Blocked
    }
}

pub fn save(path: &Path, config: &Config) -> io::Result<()> {
    let temp = path.with_extension("tmp");
    {
        let mut f = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&temp)?;
        f.write_all(&config.encode())?;
        f.sync_all()?;
    }
    let ok = unsafe {
        MoveFileExW(
            path_units(&temp).as_ptr(),
            path_units(path).as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

pub unsafe fn app_data() -> Option<PathBuf> {
    let mut raw = null_mut();
    let result = SHGetKnownFolderPath(&FOLDERID_RoamingAppData, 0, null_mut(), &mut raw);
    if result < 0 || raw.is_null() {
        return None;
    }
    let mut len = 0;
    while *raw.add(len) != 0 {
        len += 1;
    }
    let path = PathBuf::from(std::ffi::OsString::from_wide(std::slice::from_raw_parts(
        raw, len,
    )));
    CoTaskMemFree(raw.cast());
    Some(path.join("SOCD Desk"))
}

pub unsafe fn text(h: HWND, id: i32, value: &str) {
    SetDlgItemTextW(h, id, wide(value).as_ptr());
}
pub unsafe fn field(h: HWND, id: i32) -> String {
    let child = GetDlgItem(h, id);
    let len = GetWindowTextLengthW(child).clamp(0, 12000);
    let mut buf = vec![0u16; len as usize + 1];
    let read = GetWindowTextW(child, buf.as_mut_ptr(), buf.len() as i32);
    String::from_utf16_lossy(&buf[..read.max(0) as usize])
}
pub unsafe fn check(h: HWND, id: i32, on: bool) {
    CheckDlgButton(h, id, if on { BST_CHECKED } else { BST_UNCHECKED });
}
pub unsafe fn checked(h: HWND, id: i32) -> bool {
    IsDlgButtonChecked(h, id) == BST_CHECKED
}

pub unsafe fn combo(h: HWND, id: i32, values: &[&str], selected: usize) {
    SendDlgItemMessageW(h, id, CB_RESETCONTENT, 0, 0);
    for value in values {
        SendDlgItemMessageW(h, id, CB_ADDSTRING, 0, wide(value).as_ptr() as LPARAM);
    }
    SendDlgItemMessageW(h, id, CB_SETCURSEL, selected, 0);
}
pub unsafe fn selected(h: HWND, id: i32) -> Option<usize> {
    SendDlgItemMessageW(h, id, CB_GETCURSEL, 0, 0)
        .try_into()
        .ok()
}

pub unsafe fn key_name(scan: u8) -> String {
    let mut buf = [0u16; 64];
    let len = GetKeyNameTextW(i32::from(scan) << 16, buf.as_mut_ptr(), buf.len() as i32);
    if len == 0 {
        format!("{scan:02X}")
    } else {
        String::from_utf16_lossy(&buf[..len as usize])
    }
}

pub unsafe fn bind(h: HWND, id: i32, hotkey: u16) -> bool {
    let flags = hotkey >> 8;
    let modifiers = MOD_NOREPEAT
        | if flags & 1 != 0 { MOD_SHIFT } else { 0 }
        | if flags & 2 != 0 { MOD_CONTROL } else { 0 }
        | if flags & 4 != 0 { MOD_ALT } else { 0 };
    RegisterHotKey(h, id, modifiers, u32::from(hotkey as u8)) != 0
}

pub unsafe fn startup_configured() -> bool {
    let mut bytes = 0;
    RegGetValueW(
        HKEY_CURRENT_USER,
        wide(RUN_KEY).as_ptr(),
        wide(RUN_VALUE).as_ptr(),
        RRF_RT_REG_SZ,
        null_mut(),
        null_mut(),
        &mut bytes,
    ) == ERROR_SUCCESS
}

pub unsafe fn set_startup(on: bool, exe: &str) -> bool {
    let name = wide(RUN_VALUE);
    let key = wide(RUN_KEY);
    if !on {
        let r = RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr());
        return r == ERROR_SUCCESS || r == ERROR_FILE_NOT_FOUND;
    }
    if exe.is_empty() {
        return false;
    }
    let value = wide(&format!("\"{exe}\" --tray"));
    RegSetKeyValueW(
        HKEY_CURRENT_USER,
        key.as_ptr(),
        name.as_ptr(),
        REG_SZ,
        value.as_ptr().cast(),
        (value.len() * 2) as u32,
    ) == ERROR_SUCCESS
}

pub unsafe fn choose_app(h: HWND) -> Option<String> {
    let mut buffer = vec![0u16; 32768];
    let filter = wide("EXE (*.exe)\0*.exe\0");
    let mut picker = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: h,
        lpstrFilter: filter.as_ptr(),
        lpstrFile: buffer.as_mut_ptr(),
        nMaxFile: buffer.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER,
        ..Default::default()
    };
    if GetOpenFileNameW(&mut picker) == 0 {
        return None;
    }
    let len = buffer.iter().position(|v| *v == 0)?;
    String::from_utf16(&buffer[..len]).ok()
}

pub unsafe fn shortcut(h: HWND) -> u16 {
    SendDlgItemMessageW(h, HOT, HKM_GETHOTKEY, 0, 0) as u16
}
