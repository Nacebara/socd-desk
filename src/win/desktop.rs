//! UI-thread-only Windows integration and retained backing bitmap.
use super::{
    canvas::{self, HEIGHT, WIDTH},
    inspect,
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
    Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
        DWMWCP_ROUND,
    },
    Graphics::Gdi::*,
    System::{DataExchange::*, Memory::*, Threading::*},
    UI::{Accessibility::*, HiDpi::GetDpiForWindow, Shell::*, WindowsAndMessaging::*},
};
pub fn dpi(h: HWND) -> u32 {
    match unsafe { GetDpiForWindow(h) } {
        0 => 96,
        dpi => dpi,
    }
}
pub fn px(v: f32, d: u32) -> i32 {
    (v * d as f32 / 96.).round() as i32
}
pub unsafe fn client_scale(h: HWND) -> u32 {
    let mut client = RECT::default();
    GetClientRect(h, &mut client);
    if client.right <= 0 {
        return dpi(h);
    }
    ((client.right * 96 + WIDTH / 2) / WIDTH).max(1) as u32
}

fn fit_window(work: RECT, anchor: RECT, dpi: u32, center: bool) -> (i32, i32, i32, i32) {
    let available_width = work.right - work.left;
    let available_height = work.bottom - work.top;
    let scale = dpi
        .min((available_width * 96 / WIDTH).max(1) as u32)
        .min((available_height * 96 / HEIGHT).max(1) as u32);
    let width = px(WIDTH as f32, scale);
    let height = px(HEIGHT as f32, scale);
    let x = if center {
        work.left + (available_width - width) / 2
    } else {
        anchor
            .left
            .clamp(work.left, (work.right - width).max(work.left))
    };
    let y = if center {
        work.top + (available_height - height) / 2
    } else {
        anchor
            .top
            .clamp(work.top, (work.bottom - height).max(work.top))
    };
    (x, y, width, height)
}

pub unsafe fn fit(h: HWND, dpi: u32, suggested: Option<RECT>, center: bool) {
    let mut anchor = RECT::default();
    if let Some(r) = suggested {
        anchor = r;
    } else if GetWindowRect(h, &mut anchor) == 0 {
        return;
    }
    let monitor = MonitorFromRect(&anchor, MONITOR_DEFAULTTONEAREST);
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if GetMonitorInfoW(monitor, &mut info) == 0 {
        return;
    }
    let (x, y, width, height) = fit_window(info.rcWork, anchor, dpi, center);
    SetWindowPos(
        h,
        null_mut(),
        x,
        y,
        width,
        height,
        SWP_NOZORDER | SWP_NOACTIVATE | if center { SWP_FRAMECHANGED } else { 0 },
    );
}

pub unsafe fn animations() -> bool {
    let mut enabled = 0i32;
    !high()
        && SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&mut enabled as *mut i32).cast(),
            0,
        ) != 0
        && enabled != 0
}
pub unsafe fn frame_style(h: HWND) {
    let dark = i32::from(!high());
    // Both attributes are optional. Older DWM versions can decline either request.
    DwmSetWindowAttribute(
        h,
        DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
        (&dark as *const i32).cast(),
        4,
    );
    DwmSetWindowAttribute(
        h,
        DWMWA_WINDOW_CORNER_PREFERENCE as u32,
        (&DWMWCP_ROUND as *const i32).cast(),
        4,
    );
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
struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    original: HGDIOBJ,
}
impl Surface {
    unsafe fn new(image: canvas::Bitmap) -> Option<Self> {
        let dc = CreateCompatibleDC(null_mut());
        if dc.is_null() {
            return None;
        }
        let bitmap = image.handle();
        let original = SelectObject(dc, bitmap);
        if original.is_null() {
            DeleteDC(dc);
            if !bitmap.is_null() {
                DeleteObject(bitmap);
            }
            return None;
        }
        Some(Self {
            dc,
            bitmap,
            original,
        })
    }
}
impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.original);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}
struct Frame {
    surface: Surface,
    marks: Vec<canvas::Mark>,
    scale: u32,
    high: bool,
}
thread_local! {static FRAME:RefCell<Option<Frame>>=const{RefCell::new(None)};}
pub fn release() {
    FRAME.replace(None);
}
pub unsafe fn blit(dc: HDC, from: RECT, to: POINT) {
    FRAME.with_borrow(|frame| {
        if let Some(frame) = frame {
            BitBlt(
                dc,
                to.x,
                to.y,
                from.right - from.left,
                from.bottom - from.top,
                frame.surface.dc,
                from.left,
                from.top,
                SRCCOPY,
            );
        }
    });
}
pub unsafe fn paint_child(parent: HWND, item: &windows_sys::Win32::UI::Controls::DRAWITEMSTRUCT) {
    let mut pt = POINT::default();
    MapWindowPoints(item.hwndItem, parent, &mut pt, 1);
    blit(
        item.hDC,
        RECT {
            left: pt.x,
            top: pt.y,
            right: pt.x + item.rcItem.right,
            bottom: pt.y + item.rcItem.bottom,
        },
        POINT::default(),
    );
}

fn damage(
    before: &[canvas::Mark],
    after: &[canvas::Mark],
    scale: u32,
    bounds: RECT,
) -> Option<RECT> {
    let mut changed = RECT {
        left: bounds.right,
        top: bounds.bottom,
        right: 0,
        bottom: 0,
    };
    for i in 0..before.len().max(after.len()) {
        let old = before.get(i);
        let new = after.get(i);
        if old != new {
            for mark in old.into_iter().chain(new) {
                let area = mark.pixel_bounds(scale as f32 / 96.);
                changed.left = changed.left.min(area.left.max(0));
                changed.top = changed.top.min(area.top.max(0));
                changed.right = changed.right.max(area.right.min(bounds.right));
                changed.bottom = changed.bottom.max(area.bottom.min(bounds.bottom));
            }
        }
    }
    (changed.left < changed.right && changed.top < changed.bottom).then_some(changed)
}

unsafe fn paint_frame(marks: Vec<canvas::Mark>, scale: u32, high: bool) -> Option<RECT> {
    let bounds = RECT {
        left: 0,
        top: 0,
        right: px(WIDTH as f32, scale),
        bottom: px(HEIGHT as f32, scale),
    };
    let factor = scale as f32 / 96.;
    FRAME.with_borrow_mut(|frame| {
        if let Some(current) = frame
            .as_mut()
            .filter(|f| f.scale == scale && f.high == high)
        {
            let area = damage(&current.marks, &marks, scale, bounds)?;
            // Patches share the scene's device transform, so text and strokes stay pixel-aligned.
            if let Some(patch) = canvas::bitmap_region(&marks, factor, high, area)
                .and_then(|image| Surface::new(image))
            {
                if BitBlt(
                    current.surface.dc,
                    area.left,
                    area.top,
                    area.right - area.left,
                    area.bottom - area.top,
                    patch.dc,
                    0,
                    0,
                    SRCCOPY,
                ) != 0
                {
                    current.marks = marks;
                    return Some(area);
                }
            }
        }
        let surface = Surface::new(canvas::bitmap(&marks, factor, high)?)?;
        *frame = Some(Frame {
            surface,
            marks,
            scale,
            high,
        });
        Some(bounds)
    })
}

struct Control {
    hwnd: HWND,
    position: [i32; 4],
    name: String,
}
#[derive(Default)]
pub struct Controls {
    children: BTreeMap<i32, Control>,
    order: Vec<i32>,
}
impl Controls {
    pub fn contains(&self, id: i32) -> bool {
        id < 1000 && self.children.contains_key(&id)
    }
}

pub unsafe fn draw(h: HWND, d: &Display, controls: &mut Controls) {
    let scene = d.scene();
    let scale = client_scale(h);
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
    let area = paint_frame(scene.marks, scale, high());
    controls.children.retain(|id, child| {
        let keep = hits.iter().any(|i| i.id == *id);
        if !keep {
            DestroyWindow(child.hwnd);
        }
        keep
    });
    let mut retry_order = false;
    let order: Vec<_> = hits
        .iter()
        .filter(|hit| hit.id < 1000)
        .map(|hit| hit.id)
        .collect();
    for hit in hits {
        let button = hit.id < 1000;
        let left = px(hit.r.x, scale);
        let top = px(hit.r.y, scale);
        let w = px(hit.r.x + hit.r.w, scale) - left;
        let height = px(hit.r.y + hit.r.h, scale) - top;
        let position = [left, top, w, height];
        let child = controls.children.entry(hit.id).or_insert_with(|| {
            let hwnd = CreateWindowExW(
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
            );
            Control {
                hwnd,
                position,
                name: String::new(),
            }
        });
        if child.hwnd.is_null() {
            controls.children.remove(&hit.id);
            retry_order = true;
            continue;
        }
        if child.name != hit.name && SetWindowTextW(child.hwnd, wide(&hit.name).as_ptr()) != 0 {
            child.name = hit.name;
        }
        if child.position != position
            && SetWindowPos(
                child.hwnd,
                null_mut(),
                left,
                top,
                w,
                height,
                SWP_NOACTIVATE | SWP_NOZORDER,
            ) != 0
        {
            child.position = position;
        }
    }
    if controls.order != order || retry_order {
        // IsDialogMessage walks native tab stops in their sibling Z order.
        let mut after = HWND_TOP;
        for id in &order {
            if let Some(child) = controls.children.get(id) {
                SetWindowPos(
                    child.hwnd,
                    after,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
                after = child.hwnd;
            }
        }
        controls.order = if retry_order { Vec::new() } else { order };
    }
    if let Some(area) = area {
        RedrawWindow(h, &area, null_mut(), RDW_INVALIDATE | RDW_ALLCHILDREN);
    }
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
    let mut p = POINT::default();
    GetCursorPos(&mut p);
    let focus = windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus();
    let mut r = RECT::default();
    if !focus.is_null() && GetWindowRect(focus, &mut r) != 0 {
        p = POINT {
            x: r.left,
            y: r.bottom,
        };
    }
    popup(h, labels, p)
}
pub unsafe fn popup(h: HWND, labels: &[String], p: POINT) -> Option<usize> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        config::Config,
        win::{input::Status, renders},
    };

    #[test]
    fn main_window_fits_a_secondary_1080p_monitor_at_200_percent() {
        let work = RECT {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1040,
        };
        let anchor = RECT {
            left: -50,
            top: 200,
            right: 1470,
            bottom: 1360,
        };
        let (x, y, width, height) = fit_window(work, anchor, 192, false);
        assert!(x >= work.left && y >= work.top);
        assert_eq!(x + width, work.right);
        assert_eq!(y + height, work.bottom);
        assert!(width > WIDTH && height > HEIGHT);
        assert_eq!(
            fit_window(work, anchor, 96, true),
            (-1340, 230, WIDTH, HEIGHT)
        );
    }

    #[test]
    fn a_key_preview_change_does_not_invalidate_the_window_shell() {
        let mut display = renders::initial(Config::default());
        display.status = Status::Active;
        let original = display.scene();
        display.down = 3;
        display.output = 2;
        let updated = display.scene();
        let bounds = RECT {
            left: 0,
            top: 0,
            right: WIDTH,
            bottom: HEIGHT,
        };
        let area = damage(&original.marks, &updated.marks, 96, bounds).unwrap();
        assert!(area.left >= 305 && area.top >= 113);
        assert!(area.right <= 739 && area.bottom <= 422);
        assert!(damage(&updated.marks, &updated.marks, 96, bounds).is_none());
    }
}
