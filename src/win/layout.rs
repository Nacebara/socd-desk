use std::ptr::null_mut;
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Gdi::{
        CreateRectRgn, DeleteObject, GetMonitorInfoW, MapWindowPoints, MonitorFromWindow,
        SetWindowRgn, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    },
    UI::{
        HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow},
        WindowsAndMessaging::*,
    },
};

pub const D_MAIN: usize = 103;
pub const NAV_HOME: i32 = 1001;
pub const NAV_CHECK: i32 = 1002;
pub const NAV_SETTINGS: i32 = 1003;
pub const STATUS: i32 = 1010;
pub const REASON: i32 = 1011;
pub const SWITCH: i32 = 1012;
pub const SCOPE: i32 = 1013;
pub const PAIRS_LABEL: i32 = 1014;
pub const MODE_SUM1: i32 = 1015;
pub const MODE_SUM2: i32 = 1016;
pub const NOTICE: i32 = 1017;
pub const MODE_LABEL: i32 = 1018;
pub const CHECK_TITLE: i32 = 1020;
pub const CHECK_CHOICES: i32 = 1021;
pub const CHECK_START: i32 = 1022;
pub const CHECK_INSTRUCTIONS: i32 = 1023;
pub const CHECK_RESULT: i32 = 1024;
pub const CHECK_EXPECT_LABEL: i32 = 1025;
pub const CHECK_EXPECT: i32 = 1026;
pub const CHECK_RECEIVED_LABEL: i32 = 1027;
pub const CHECK_RECEIVED: i32 = 1028;
pub const SETTINGS_TITLE: i32 = 1100;
pub const KEY1: i32 = 1101;
pub const KEY4: i32 = 1104;
pub const MODE1: i32 = 1105;
pub const HOT_LABEL: i32 = 1107;
pub const HOT: i32 = 1108;
pub const APP_LABEL: i32 = 1109;
pub const APPS: i32 = 1110;
pub const ADD_APP: i32 = 1111;
pub const STARTUP: i32 = 1112;
pub const BEEP: i32 = 1113;
pub const DIAG: i32 = 1114;
pub const LANG: i32 = 1115;
pub const STATS: i32 = 1116;
pub const REFRESH: i32 = 1117;
pub const SAVE: i32 = 1118;
pub const RESET_DRAFT: i32 = 1119;
pub const SETTINGS_NOTICE: i32 = 1120;
pub const STRICT_KEYBOARD: i32 = 1121;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum View {
    Home,
    Check,
    Settings,
}
impl View {
    pub fn nav(self) -> i32 {
        match self {
            Self::Home => NAV_HOME,
            Self::Check => NAV_CHECK,
            Self::Settings => NAV_SETTINGS,
        }
    }
}

pub unsafe fn dialog_rect(h: HWND, left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    let mut rect = RECT {
        left,
        top,
        right,
        bottom,
    };
    MapDialogRect(h, &mut rect);
    rect
}
const SETTINGS_CONTROLS: [i32; 22] = [
    SETTINGS_TITLE,
    KEY1,
    KEY1 + 1,
    KEY1 + 2,
    KEY4,
    MODE1,
    MODE1 + 1,
    HOT_LABEL,
    HOT,
    APP_LABEL,
    APPS,
    ADD_APP,
    STARTUP,
    BEEP,
    DIAG,
    LANG,
    STATS,
    REFRESH,
    SAVE,
    RESET_DRAFT,
    SETTINGS_NOTICE,
    STRICT_KEYBOARD,
];

pub unsafe fn show(h: HWND, view: View) {
    for (first, last, visible) in [
        (STATUS, MODE_LABEL, view == View::Home),
        (CHECK_TITLE, CHECK_RECEIVED, view == View::Check),
        (SETTINGS_TITLE, STRICT_KEYBOARD, view == View::Settings),
    ] {
        for id in first..=last {
            ShowWindow(GetDlgItem(h, id), if visible { SW_SHOWNA } else { SW_HIDE });
        }
    }
}

pub struct Position {
    x: i32,
    y: i32,
}

pub unsafe fn settings_positions(h: HWND) -> [Position; 22] {
    use std::ptr::null_mut;
    use windows_sys::Win32::{Foundation::POINT, Graphics::Gdi::MapWindowPoints};
    let unit = dialog_rect(h, 0, 0, 328, 324);
    SETTINGS_CONTROLS.map(|id| {
        let mut r = RECT::default();
        GetWindowRect(GetDlgItem(h, id), &mut r);
        let mut origin = POINT {
            x: r.left,
            y: r.top,
        };
        MapWindowPoints(null_mut(), h, &mut origin, 1);
        Position {
            x: (origin.x * 328 + unit.right / 2) / unit.right.max(1),
            y: (origin.y * 324 + unit.bottom / 2) / unit.bottom.max(1),
        }
    })
}

pub unsafe fn position_settings(h: HWND, positions: &[Position; 22], offset: i32) {
    let area = dialog_rect(h, 0, 39, 328, 324);
    for (id, pos) in SETTINGS_CONTROLS.into_iter().zip(positions) {
        let control = GetDlgItem(h, id);
        let p = dialog_rect(h, 0, 0, pos.x, pos.y);
        let y = p.bottom - offset;
        let mut old = RECT::default();
        GetWindowRect(control, &mut old);
        let region = if y < area.top {
            let width = old.right - old.left;
            let height = old.bottom - old.top;
            let visible_from = (area.top - y).min(height);
            CreateRectRgn(0, visible_from, width, height)
        } else {
            null_mut()
        };
        if SetWindowRgn(control, region, 0) == 0 && !region.is_null() {
            DeleteObject(region);
        }
        SetWindowPos(
            control,
            null_mut(),
            p.right,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

pub unsafe fn scroll_for_focus(h: HWND, control: HWND) -> Option<i32> {
    use windows_sys::Win32::Foundation::POINT;
    if GetParent(control) != h || !SETTINGS_CONTROLS.contains(&GetDlgCtrlID(control)) {
        return None;
    }
    let top = dialog_rect(h, 0, 40, 0, 40).bottom;
    let mut area = RECT::default();
    GetClientRect(h, &mut area);
    let mut r = RECT::default();
    GetWindowRect(control, &mut r);
    MapWindowPoints(null_mut(), h, (&mut r as *mut RECT).cast::<POINT>(), 2);
    if r.top < top {
        Some(r.top - top)
    } else if r.bottom > area.bottom - 5 {
        Some(r.bottom - area.bottom + 5)
    } else {
        None
    }
}

pub unsafe fn resize(h: HWND, view: View) -> i32 {
    let mut rect = dialog_rect(
        h,
        0,
        0,
        328,
        match view {
            View::Home => 215,
            View::Check => 198,
            View::Settings => 339,
        },
    );
    AdjustWindowRectExForDpi(
        &mut rect,
        GetWindowLongW(h, GWL_STYLE) as u32,
        0,
        GetWindowLongW(h, GWL_EXSTYLE) as u32,
        GetDpiForWindow(h).max(96),
    );
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    let mut current = RECT::default();
    GetWindowRect(h, &mut current);
    let mut monitor = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let screen = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
    let (x, y, fit) = if GetMonitorInfoW(screen, &mut monitor) != 0 {
        let area = monitor.rcWork;
        let fit = height.min(area.bottom - area.top);
        (
            current
                .left
                .clamp(area.left, (area.right - width).max(area.left)),
            current.top.clamp(area.top, area.bottom - fit),
            fit,
        )
    } else {
        (current.left, current.top, height)
    };
    SetWindowPos(
        h,
        null_mut(),
        x,
        y,
        width,
        fit,
        SWP_NOZORDER | SWP_NOACTIVATE,
    );
    height - fit
}
