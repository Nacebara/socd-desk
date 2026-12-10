use super::wide;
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
    Globalization::{CompareStringOrdinal, CSTR_EQUAL},
    Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH},
    System::{Com::CoTaskMemFree, Registry::*},
    UI::{Controls::Dialogs::*, Input::KeyboardAndMouse::*, Shell::*},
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
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temp = path.with_extension(format!("{}-{stamp}.tmp", std::process::id()));
    let mut f = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temp)?;
    let written = (|| {
        f.write_all(&config.encode())?;
        f.sync_all()
    })();
    drop(f);
    let result = written.and_then(|()| {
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
    });
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Startup {
    Disabled,
    Current,
    Other,
}

fn startup_command() -> Option<Vec<u16>> {
    let exe = std::env::current_exe().ok()?;
    Some(
        [u16::from(b'"')]
            .into_iter()
            .chain(exe.as_os_str().encode_wide())
            .chain(wide("\" --tray"))
            .collect(),
    )
}

fn matches_startup_command(value: &[u16], expected: &[u16]) -> bool {
    let Some(value) = value.strip_suffix(&[0]) else {
        return false;
    };
    let Some(expected) = expected.strip_suffix(&[0]) else {
        return false;
    };
    // Both buffers live through the call, and the lengths exclude their terminators.
    unsafe {
        CompareStringOrdinal(
            value.as_ptr(),
            value.len() as i32,
            expected.as_ptr(),
            expected.len() as i32,
            1,
        ) == CSTR_EQUAL
    }
}

pub unsafe fn startup_state() -> Startup {
    let key = wide(RUN_KEY);
    let name = wide(RUN_VALUE);
    let mut bytes = 0;
    if RegGetValueW(
        HKEY_CURRENT_USER,
        key.as_ptr(),
        name.as_ptr(),
        RRF_RT_REG_SZ,
        null_mut(),
        null_mut(),
        &mut bytes,
    ) != ERROR_SUCCESS
    {
        return Startup::Disabled;
    }
    let Some(command) = startup_command() else {
        return Startup::Other;
    };
    if bytes == 0 || bytes % 2 != 0 || bytes > 65_536 {
        return Startup::Other;
    }
    let mut value = vec![0u16; bytes as usize / 2];
    if RegGetValueW(
        HKEY_CURRENT_USER,
        key.as_ptr(),
        name.as_ptr(),
        RRF_RT_REG_SZ,
        null_mut(),
        value.as_mut_ptr().cast(),
        &mut bytes,
    ) != ERROR_SUCCESS
    {
        return Startup::Other;
    }
    value.truncate(bytes as usize / 2);
    if matches_startup_command(&value, &command) {
        Startup::Current
    } else {
        Startup::Other
    }
}

pub unsafe fn set_startup(on: bool) -> bool {
    let name = wide(RUN_VALUE);
    let key = wide(RUN_KEY);
    if !on {
        let r = RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr());
        return r == ERROR_SUCCESS || r == ERROR_FILE_NOT_FOUND;
    }
    let Some(value) = startup_command() else {
        return false;
    };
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;

    #[test]
    fn startup_command_distinguishes_the_current_copy_and_stale_paths() {
        let current = wide(r#""C:\Apps\SOCD Desk\socd-desk.exe" --tray"#);
        let same = wide(r#""c:\apps\SOCD Desk\SOCd-Desk.exe" --tray"#);
        let moved = wide(r#""D:\Portable\socd-desk.exe" --tray"#);
        let missing_argument = wide(r#""C:\Apps\SOCD Desk\socd-desk.exe""#);
        assert!(matches_startup_command(&same, &current));
        assert!(!matches_startup_command(&moved, &current));
        assert!(!matches_startup_command(&missing_argument, &current));
        assert!(!matches_startup_command(&same[..same.len() - 1], &current));
    }

    #[test]
    fn failed_replacement_preserves_settings_and_cleans_up() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let folder =
            std::env::temp_dir().join(format!("socd-settings-{}-{stamp}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(folder.clone());
        let path = folder.join("settings.ini");
        let prior = Config::default();
        let next = Config {
            enabled: false,
            ..Config::default()
        };
        save(&path, &prior).unwrap();

        let locked = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        assert!(save(&path, &next).is_err());
        drop(locked);

        assert_eq!(fs::read(&path).unwrap(), prior.encode());
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        save(&path, &next).unwrap();
        assert_eq!(fs::read(&path).unwrap(), next.encode());
    }
}
