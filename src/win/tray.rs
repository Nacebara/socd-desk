use super::{input::Status, module};
use std::mem::size_of;
use windows_sys::{
    core::GUID,
    Win32::{
        Foundation::{HWND, POINT, RECT},
        UI::{
            HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi},
            Shell::*,
            WindowsAndMessaging::*,
        },
    },
};

const ID: u32 = 1;
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;
const GUID: GUID = GUID::from_u128(0x43f34281_0921_4be5_a19d_c8fd9902e926);

#[derive(Clone, Copy)]
struct Registration {
    guid: bool,
    version4: bool,
}

#[derive(Default)]
pub struct Tray(Option<Registration>);

pub enum Event {
    Open,
    Menu(POINT),
}

fn resource(status: Status) -> u16 {
    match status {
        Status::Active | Status::AwaitingInput => 101,
        Status::Off | Status::PairsOff => 102,
        Status::Starting | Status::Outside | Status::Settings | Status::Held => 104,
        _ => 105,
    }
}

fn identity(h: HWND, guid: bool) -> NOTIFYICONDATAW {
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: h,
        uID: ID,
        ..Default::default()
    };
    if guid {
        data.uFlags = NIF_GUID;
        data.guidItem = GUID;
    }
    data
}

fn copy_text(dst: &mut [u16], text: &str) {
    let Some((_, mut available)) = dst.split_last_mut() else {
        return;
    };
    for ch in text.chars() {
        let Some((slot, rest)) = available.split_at_mut_checked(ch.len_utf16()) else {
            break;
        };
        ch.encode_utf16(slot);
        available = rest;
    }
}

unsafe fn install(h: HWND, guid: bool, message: u32, status: Status, tip: &str, op: u32) -> bool {
    let mut data = identity(h, guid);
    data.uFlags |= NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
    data.uCallbackMessage = message;
    let shell = FindWindowW(windows_sys::core::w!("Shell_TrayWnd"), std::ptr::null());
    let dpi = if shell.is_null() {
        GetDpiForWindow(h)
    } else {
        GetDpiForWindow(shell)
    };
    let size = GetSystemMetricsForDpi(SM_CXSMICON, dpi.max(96));
    let name = usize::from(resource(status)) as *const u16;
    // LoadImage without LR_SHARED returns a handle owned by this call.
    let owned = LoadImageW(module(), name, IMAGE_ICON, size, size, LR_DEFAULTCOLOR) as HICON;
    data.hIcon = if owned.is_null() {
        LoadIconW(module(), name)
    } else {
        owned
    };
    copy_text(&mut data.szTip, tip);
    let ok = !data.hIcon.is_null() && Shell_NotifyIconW(op, &data) != 0;
    if !owned.is_null() {
        DestroyIcon(owned);
    }
    ok
}

impl Tray {
    pub fn present(&self) -> bool {
        self.0.is_some()
    }

    pub unsafe fn add(&mut self, h: HWND, message: u32, status: Status, tip: &str) -> bool {
        // An unsigned portable EXE moved to another path may lose its GUID registration.
        // Use the window-local identity in that case so the application stays reachable.
        self.0 = [true, false].into_iter().find_map(|guid| {
            if !install(h, guid, message, status, tip, NIM_ADD) {
                return None;
            }
            let mut data = identity(h, guid);
            data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            let version4 = Shell_NotifyIconW(NIM_SETVERSION, &data) != 0;
            Some(Registration { guid, version4 })
        });
        self.present()
    }

    pub unsafe fn modify(&self, h: HWND, message: u32, status: Status, tip: &str) {
        if let Some(registration) = self.0 {
            install(h, registration.guid, message, status, tip, NIM_MODIFY);
        }
    }

    pub unsafe fn delete(&mut self, h: HWND) {
        if let Some(registration) = self.0.take() {
            Shell_NotifyIconW(NIM_DELETE, &identity(h, registration.guid));
        }
    }

    pub unsafe fn hint(&self, h: HWND, message: &str) -> bool {
        let Some(registration) = self.0 else {
            return false;
        };
        let mut data = identity(h, registration.guid);
        data.uFlags |= NIF_INFO;
        copy_text(&mut data.szInfo, message);
        Shell_NotifyIconW(NIM_MODIFY, &data) != 0
    }

    pub unsafe fn event(&self, h: HWND, l: isize) -> Option<Event> {
        let registration = self.0?;
        let message = if registration.version4 {
            l as u16 as u32
        } else {
            l as u32
        };
        match message {
            NIN_SELECT | NIN_KEYSELECT => Some(Event::Open),
            WM_LBUTTONUP if !registration.version4 => Some(Event::Open),
            WM_CONTEXTMENU | WM_RBUTTONUP => {
                if message == WM_RBUTTONUP && registration.version4 {
                    return None;
                }
                let mut point = POINT::default();
                let mut rectangle = RECT::default();
                let key = NOTIFYICONIDENTIFIER {
                    cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
                    hWnd: h,
                    uID: ID,
                    guidItem: if registration.guid {
                        GUID
                    } else {
                        GUID::default()
                    },
                };
                if Shell_NotifyIconGetRect(&key, &mut rectangle) >= 0 {
                    point = POINT {
                        x: rectangle.left,
                        y: rectangle.bottom,
                    };
                } else {
                    GetCursorPos(&mut point);
                }
                Some(Event::Menu(point))
            }
            _ => None,
        }
    }

    pub unsafe fn restore_focus(&self, h: HWND) {
        if let Some(registration) = self.0 {
            Shell_NotifyIconW(NIM_SETFOCUS, &identity(h, registration.guid));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn awaiting_input_and_active_share_the_enabled_icon() {
        assert_eq!(resource(Status::AwaitingInput), resource(Status::Active));
        let mut states = [Status::Active, Status::Off, Status::Outside, Status::Hook].map(resource);
        states.sort_unstable();
        assert_eq!(states, [101, 102, 104, 105]);
    }
}
