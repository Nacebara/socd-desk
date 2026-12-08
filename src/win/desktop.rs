//! UI-thread-only Windows integration and retained backing bitmap.
use super::{
    canvas, inspect,
    scene::{Display, Hit},
    wide,
};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    mem::size_of,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::{DataExchange::*, Memory::*, Threading::*},
    UI::{Accessibility::*, HiDpi::GetDpiForWindow, Shell::*, WindowsAndMessaging::*},
};
pub fn dpi(h: HWND) -> u32 {
    unsafe { GetDpiForWindow(h) }.max(96)
}
pub fn px(v: f32, d: u32) -> i32 {
    (v * d as f32 / 96.).round() as i32
}
pub unsafe fn high() -> bool {
    let mut h = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    SystemParametersInfoW(
        SPI_GETHIGHCONTRAST,
        h.cbSize,
        (&mut h as *mut HIGHCONTRASTW).cast(),
        0,
    ) != 0
        && h.dwFlags & HCF_HIGHCONTRASTON != 0
}
thread_local! {static FRAME:RefCell<(HBITMAP,u32)>=const{RefCell::new((null_mut(),96))};}
pub unsafe fn release() {
    FRAME.with_borrow_mut(|f| {
        if !f.0.is_null() {
            DeleteObject(f.0);
            f.0 = null_mut();
        }
    });
}
pub unsafe fn blit(dc: HDC, x: i32, y: i32, w: i32, h: i32) {
    FRAME.with_borrow(|f| {
        if !f.0.is_null() {
            let mem = CreateCompatibleDC(dc);
            if !mem.is_null() {
                let old = SelectObject(mem, f.0);
                BitBlt(dc, 0, 0, w, h, mem, x, y, SRCCOPY);
                SelectObject(mem, old);
                DeleteDC(mem);
            }
        }
    });
}
pub unsafe fn paint_child(parent: HWND, item: &windows_sys::Win32::UI::Controls::DRAWITEMSTRUCT) {
    let mut pt = POINT::default();
    MapWindowPoints(item.hwndItem, parent, &mut pt, 1);
    blit(item.hDC, pt.x, pt.y, item.rcItem.right, item.rcItem.bottom);
}
pub unsafe fn draw(h: HWND, d: &Display, children: &mut BTreeMap<i32, HWND>) {
    let scene = d.scene();
    let scale = dpi(h);
    let Some(image) = canvas::bitmap(&scene.marks, scale as f32 / 96., high()) else {
        return;
    };
    let bitmap = image.handle();
    if bitmap.is_null() {
        return;
    }
    release();
    FRAME.with_borrow_mut(|f| *f = (bitmap, scale));
    let mut hits = scene.hits;
    // Native BUTTON and STATIC HWNDs expose the actual localized text to MSAA/UIA.
    // Noninteractive text lying inside a button already has an accessible button name.
    for (i, m) in scene.marks.iter().enumerate() {
        if let canvas::Mark::Text(r, s, ..) = m {
            if s.is_empty()
                || hits.iter().any(|a| {
                    a.id < 1000
                        && r.x < a.r.x + a.r.w
                        && r.x + r.w > a.r.x
                        && r.y < a.r.y + a.r.h
                        && r.y + r.h > a.r.y
                })
            {
                continue;
            }
            hits.push(Hit {
                id: 1000 + i as i32,
                r: *r,
                name: s.clone(),
            });
        }
    }
    children.retain(|id, child| {
        let keep = hits.iter().any(|i| i.id == *id);
        if !keep {
            DestroyWindow(*child);
        }
        keep
    });
    for hit in hits {
        let button = hit.id < 1000;
        let left = px(hit.r.x, scale);
        let top = px(hit.r.y, scale);
        let w = px(hit.r.x + hit.r.w, scale) - left;
        let height = px(hit.r.y + hit.r.h, scale) - top;
        let hwnd = *children.entry(hit.id).or_insert_with(|| {
            CreateWindowExW(
                0,
                wide(if button { "BUTTON" } else { "STATIC" }).as_ptr(),
                null(),
                WS_CHILD
                    | WS_VISIBLE
                    | if button {
                        WS_TABSTOP | BS_OWNERDRAW as u32
                    } else {
                        0x000D
                    },
                left,
                top,
                w,
                height,
                h,
                hit.id as usize as HMENU,
                super::module(),
                null(),
            )
        });
        if hwnd.is_null() {
            continue;
        }
        SetWindowTextW(hwnd, wide(&hit.name).as_ptr());
        SetWindowPos(
            hwnd,
            null_mut(),
            left,
            top,
            w,
            height,
            SWP_NOACTIVATE | SWP_NOZORDER,
        );
    }
    RedrawWindow(h, null(), null_mut(), RDW_INVALIDATE | RDW_ALLCHILDREN);
}
pub unsafe fn open(h: HWND, arg: &str) -> bool {
    ShellExecuteW(
        h,
        wide("open").as_ptr(),
        wide(arg).as_ptr(),
        null(),
        null(),
        SW_SHOWNORMAL,
    ) as usize
        > 32
}
pub unsafe fn elevate(h: HWND) -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let file = wide(&exe.to_string_lossy());
    let params = wide(&format!("--after-elevation {}", GetCurrentProcessId()));
    ShellExecuteW(
        h,
        wide("runas").as_ptr(),
        file.as_ptr(),
        params.as_ptr(),
        null(),
        SW_SHOWNORMAL,
    ) as usize
        > 32
}
pub unsafe fn choose(h: HWND, labels: &[String]) -> Option<usize> {
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return None;
    }
    for (i, label) in labels.iter().enumerate() {
        AppendMenuW(
            menu,
            MF_STRING,
            i + 1,
            wide(&label.replace('&', "&&")).as_ptr(),
        );
    }
    let mut p = POINT::default();
    GetCursorPos(&mut p);
    let focus = windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus();
    if !focus.is_null() {
        let mut r = RECT::default();
        GetWindowRect(focus, &mut r);
        p.x = r.left;
        p.y = r.bottom;
    }
    let id = TrackPopupMenu(
        menu,
        TPM_RETURNCMD | TPM_RIGHTBUTTON,
        p.x,
        p.y,
        0,
        h,
        null(),
    );
    DestroyMenu(menu);
    (id as usize).checked_sub(1)
}
pub unsafe fn processes() -> Vec<String> {
    unsafe extern "system" fn each(h: HWND, data: LPARAM) -> i32 {
        if IsWindowVisible(h) != 0 && GetWindowTextLengthW(h) > 0 {
            let mut pid = 0;
            GetWindowThreadProcessId(h, &mut pid);
            if pid != GetCurrentProcessId() {
                if let Some(path) = inspect(pid, true).1 {
                    (*(data as *mut Vec<String>)).push(String::from_utf16_lossy(&path));
                }
            }
        }
        1
    }
    let mut items: Vec<String> = Vec::new();
    EnumWindows(Some(each), (&mut items as *mut Vec<String>) as isize);
    items.sort_by_key(|s| s.to_lowercase());
    items.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    items
}
pub unsafe fn clipboard(h: HWND, s: &str) -> bool {
    let units = wide(s);
    let mem = GlobalAlloc(GMEM_MOVEABLE, units.len() * 2);
    if mem.is_null() {
        return false;
    }
    let p = GlobalLock(mem);
    if p.is_null() {
        GlobalFree(mem);
        return false;
    }
    std::ptr::copy_nonoverlapping(units.as_ptr(), p.cast(), units.len());
    GlobalUnlock(mem);
    if OpenClipboard(h) == 0 {
        GlobalFree(mem);
        return false;
    }
    let ok = EmptyClipboard() != 0 && !SetClipboardData(13, mem).is_null();
    CloseClipboard();
    if !ok {
        GlobalFree(mem);
    }
    ok
}
pub fn os_version() -> String {
    #[repr(C)]
    struct Version {
        size: u32,
        major: u32,
        minor: u32,
        build: u32,
        platform: u32,
        service: [u16; 128],
    }
    #[link(name = "ntdll")]
    extern "system" {
        fn RtlGetVersion(v: *mut Version) -> i32;
    }
    let mut v = Version {
        size: size_of::<Version>() as u32,
        major: 0,
        minor: 0,
        build: 0,
        platform: 0,
        service: [0; 128],
    };
    if unsafe { RtlGetVersion(&mut v) } == 0 {
        format!("{}.{}.{}", v.major, v.minor, v.build)
    } else {
        "unknown".into()
    }
}
