use super::{layout::*, wide};
use std::{
    cell::{Cell, RefCell},
    mem::size_of,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::{Dwm::DwmSetWindowAttribute, Gdi::*},
    UI::{
        Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
        Controls::*,
        HiDpi::GetDpiForWindow,
        Input::KeyboardAndMouse::GetFocus,
        Shell::DefSubclassProc,
        WindowsAndMessaging::*,
    },
};

const fn rgb(r: u32, g: u32, b: u32) -> u32 {
    r | (g << 8) | (b << 16)
}
const BG: u32 = rgb(19, 20, 22);
const PANEL: u32 = rgb(26, 27, 30);
const RAISED: u32 = rgb(37, 39, 43);
const STROKE: u32 = rgb(55, 57, 62);
const LIGHT: u32 = rgb(243, 242, 238);
const SECONDARY: u32 = rgb(190, 189, 181);
const MUTED: u32 = rgb(156, 156, 149);
const ACCENT: u32 = rgb(255, 154, 69);
const INK: u32 = rgb(40, 23, 12);

#[derive(Clone, Copy)]
struct Palette {
    bg: HBRUSH,
    field: HBRUSH,
    panel: HBRUSH,
    contrast: bool,
}
impl Palette {
    const EMPTY: Self = Self {
        bg: null_mut(),
        field: null_mut(),
        panel: null_mut(),
        contrast: true,
    };
}

struct Surface {
    view: View,
    keys: [String; 4],
    status_color: u32,
    check_keys: [(String, bool); 2],
    check_running: bool,
    font: HFONT,
    title: HFONT,
}
impl Default for Surface {
    fn default() -> Self {
        Self {
            view: View::Home,
            keys: [String::new(), String::new(), String::new(), String::new()],
            status_color: MUTED,
            check_keys: [(String::new(), false), (String::new(), false)],
            check_running: false,
            font: null_mut(),
            title: null_mut(),
        }
    }
}
thread_local! {
    static PALETTE:Cell<Palette>= const {Cell::new(Palette::EMPTY)};
    static SURFACE:RefCell<Surface>= RefCell::new(Surface::default());
}

pub unsafe fn init(h: HWND) {
    PALETTE.set(Palette {
        bg: CreateSolidBrush(BG),
        field: CreateSolidBrush(RAISED),
        panel: CreateSolidBrush(PANEL),
        contrast: false,
    });
    theme(h);
    fonts(h);
}

pub unsafe fn theme(h: HWND) {
    let mut hc = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    let contrast = SystemParametersInfoW(
        SPI_GETHIGHCONTRAST,
        hc.cbSize,
        (&mut hc as *mut HIGHCONTRASTW).cast(),
        0,
    ) != 0
        && hc.dwFlags & HCF_HIGHCONTRASTON != 0;
    PALETTE.set(Palette {
        contrast,
        ..PALETTE.get()
    });
    let dark = i32::from(!contrast);
    DwmSetWindowAttribute(h, 20, (&dark as *const i32).cast(), size_of::<i32>() as u32);
    RedrawWindow(
        h,
        null(),
        null_mut(),
        RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN,
    );
}

pub unsafe fn fonts(h: HWND) {
    let dpi = GetDpiForWindow(h).max(96) as i32;
    let dc = GetDC(h);
    let new_font = |px: i32, weight| {
        let create = |face: &str| {
            let face = wide(face);
            CreateFontW(
                -(px * dpi / 96),
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                OUT_TT_PRECIS as u32,
                CLIP_DEFAULT_PRECIS as u32,
                CLEARTYPE_QUALITY as u32,
                DEFAULT_PITCH as u32,
                face.as_ptr(),
            )
        };
        let font = create("Segoe UI");
        if !font.is_null() && !dc.is_null() {
            let previous = SelectObject(dc, font);
            let mut metric = TEXTMETRICW::default();
            let italic = GetTextMetricsW(dc, &mut metric) != 0 && metric.tmItalic != 0;
            SelectObject(dc, previous);
            if italic {
                let plain = create("Tahoma");
                if !plain.is_null() {
                    DeleteObject(font);
                    return plain;
                }
            }
        }
        font
    };
    let font = new_font(14, FW_NORMAL as i32);
    let title = new_font(22, FW_SEMIBOLD as i32);
    if !dc.is_null() {
        ReleaseDC(h, dc);
    }
    if font.is_null() || title.is_null() {
        for handle in [font, title] {
            if !handle.is_null() {
                DeleteObject(handle);
            }
        }
        return;
    }
    let old = SURFACE.with_borrow_mut(|s| {
        let old = [s.font, s.title];
        s.font = font;
        s.title = title;
        old
    });
    let groups = [
        NAV_HOME..=NAV_SETTINGS,
        STATUS..=MODE_LABEL,
        CHECK_TITLE..=CHECK_RECEIVED,
        SETTINGS_TITLE..=STRICT_KEYBOARD,
    ];
    for group in groups {
        for id in group {
            let custom = if matches!(id, STATUS | CHECK_TITLE | SETTINGS_TITLE) {
                title
            } else {
                font
            };
            SendDlgItemMessageW(h, id, WM_SETFONT, custom as usize, 0);
        }
    }
    let item_height = (22 * dpi / 96) as usize;
    for id in [MODE1, MODE1 + 1, LANG, CHECK_CHOICES] {
        SendDlgItemMessageW(h, id, CB_SETITEMHEIGHT, 0, item_height as isize);
        SendDlgItemMessageW(h, id, CB_SETITEMHEIGHT, usize::MAX, item_height as isize);
    }
    for handle in old {
        if !handle.is_null() {
            DeleteObject(handle);
        }
    }
}

pub unsafe fn refresh(
    h: HWND,
    view: View,
    keys: [String; 4],
    status: super::input::Status,
    check_keys: [(String, bool); 2],
    check_running: bool,
) {
    use super::input::Status;
    SURFACE.with_borrow_mut(|s| {
        s.view = view;
        s.keys = keys;
        s.check_keys = check_keys;
        s.check_running = check_running;
        s.status_color = match status {
            Status::Active => rgb(120, 200, 156),
            Status::Off | Status::PairsOff => MUTED,
            _ => ACCENT,
        };
    });
    RedrawWindow(h, null(), null_mut(), RDW_INVALIDATE | RDW_ALLCHILDREN);
}

unsafe fn bounds(h: HWND) -> RECT {
    let mut rect = RECT::default();
    GetClientRect(h, &mut rect);
    rect
}
unsafe fn fill(dc: HDC, rect: &RECT, color: u32) {
    let brush = CreateSolidBrush(color);
    if !brush.is_null() {
        FillRect(dc, rect, brush);
        DeleteObject(brush);
    }
}
unsafe fn outline(dc: HDC, rect: RECT, radius: i32, background: u32, border: u32) {
    let brush = CreateSolidBrush(background);
    let pen = CreatePen(PS_SOLID, 1, border);
    let old_brush = SelectObject(dc, brush);
    let old_pen = SelectObject(dc, pen);
    RoundRect(
        dc,
        rect.left,
        rect.top,
        rect.right,
        rect.bottom,
        radius,
        radius,
    );
    if !old_pen.is_null() {
        SelectObject(dc, old_pen);
    }
    if !old_brush.is_null() {
        SelectObject(dc, old_brush);
    }
    if !pen.is_null() {
        DeleteObject(pen);
    }
    if !brush.is_null() {
        DeleteObject(brush);
    }
}
unsafe fn label(dc: HDC, s: &[u16], mut rect: RECT, color: u32, format: u32) {
    SetBkMode(dc, TRANSPARENT as i32);
    SetTextColor(dc, color);
    DrawTextW(dc, s.as_ptr(), s.len() as i32, &mut rect, format);
}

unsafe fn parent(h: HWND, dc: HDC, p: Palette) {
    let rect = bounds(h);
    let bg = if p.contrast {
        GetSysColorBrush(COLOR_WINDOW)
    } else {
        p.bg
    };
    let stroke = if p.contrast {
        GetSysColor(COLOR_WINDOWTEXT)
    } else {
        STROKE
    };
    FillRect(dc, &rect, bg);
    SURFACE.with_borrow(|s| {
        fill(dc, &dialog_rect(h, 16, 34, 312, 35), stroke);
        let radii = dialog_rect(h, 0, 0, 7, 7);
        let old = SelectObject(dc, s.font);
        if s.view == View::Home {
            let panel = if p.contrast {
                GetSysColor(COLOR_WINDOW)
            } else {
                PANEL
            };
            outline(
                dc,
                dialog_rect(h, 16, 42, 312, 105),
                radii.right,
                panel,
                stroke,
            );
            if !p.contrast {
                fill(dc, &dialog_rect(h, 20, 50, 22, 68), s.status_color);
            }
            fill(dc, &dialog_rect(h, 16, 177, 312, 178), stroke);
            for (i, key) in s.keys.iter().enumerate() {
                let x = if i % 2 == 0 { 16 } else { 57 };
                let y = if i < 2 { 128 } else { 151 };
                keycap(
                    dc,
                    dialog_rect(h, x, y, x + 34, y + 19),
                    radii.right,
                    key,
                    false,
                    p.contrast,
                );
            }
        } else if s.view == View::Check {
            for (i, (key, down)) in s.check_keys.iter().enumerate() {
                let x = 234 + 41 * i as i32;
                keycap(
                    dc,
                    dialog_rect(h, x, 123, x + 36, 144),
                    radii.right,
                    key,
                    *down,
                    p.contrast,
                );
            }
        }
        if !old.is_null() {
            SelectObject(dc, old);
        }
    });
}

unsafe fn keycap(dc: HDC, rect: RECT, radius: i32, key: &str, down: bool, contrast: bool) {
    let (background, border, ink) = match (contrast, down) {
        (true, true) => (
            GetSysColor(COLOR_HIGHLIGHT),
            GetSysColor(COLOR_HIGHLIGHTTEXT),
            GetSysColor(COLOR_HIGHLIGHTTEXT),
        ),
        (true, false) => (
            GetSysColor(COLOR_WINDOW),
            GetSysColor(COLOR_WINDOWTEXT),
            GetSysColor(COLOR_WINDOWTEXT),
        ),
        (false, true) => (ACCENT, ACCENT, INK),
        (false, false) => (RAISED, STROKE, LIGHT),
    };
    outline(dc, rect, radius, background, border);
    let value = key.encode_utf16().collect::<Vec<_>>();
    let mut inside = rect;
    InflateRect(&mut inside, -4, 0);
    label(
        dc,
        &value,
        inside,
        ink,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
}

unsafe fn vertex(x: i32, y: i32, r: u16, g: u16, b: u16) -> TRIVERTEX {
    TRIVERTEX {
        x,
        y,
        Red: r << 8,
        Green: g << 8,
        Blue: b << 8,
        Alpha: 0,
    }
}

unsafe fn primary(dc: HDC, rect: RECT, radius: i32, pressed: bool) {
    outline(dc, rect, radius, ACCENT, ACCENT);
    let clip = CreateRoundRectRgn(
        rect.left + 1,
        rect.top + 1,
        rect.right - 1,
        rect.bottom - 1,
        radius,
        radius,
    );
    let state = SaveDC(dc);
    if !clip.is_null() && state != 0 {
        ExtSelectClipRgn(dc, clip, RGN_AND);
        let verts = [
            vertex(
                rect.left,
                rect.top,
                247,
                if pressed { 117 } else { 137 },
                if pressed { 43 } else { 51 },
            ),
            vertex(
                rect.right,
                rect.bottom,
                255,
                if pressed { 163 } else { 189 },
                if pressed { 74 } else { 106 },
            ),
        ];
        let mesh = GRADIENT_RECT {
            UpperLeft: 0,
            LowerRight: 1,
        };
        GdiGradientFill(
            dc,
            verts.as_ptr(),
            2,
            (&mesh as *const GRADIENT_RECT).cast(),
            1,
            GRADIENT_FILL_RECT_H,
        );
    }
    if state != 0 {
        RestoreDC(dc, state);
    }
    if !clip.is_null() {
        DeleteObject(clip);
    }
}

unsafe fn button(item: &DRAWITEMSTRUCT, p: Palette) {
    let dc = item.hDC;
    let mut rect = item.rcItem;
    let id = item.CtlID as i32;
    let pressed = item.itemState & ODS_SELECTED != 0;
    let disabled = item.itemState & ODS_DISABLED != 0;
    let nav = matches!(id, NAV_HOME | NAV_CHECK | NAV_SETTINGS);
    let (active_nav, check_running) =
        SURFACE.with_borrow(|s| (s.view.nav() == id, s.check_running));
    let highlighted = id == SWITCH || id == SAVE || (id == CHECK_START && !check_running);
    let radius = (9 * GetDpiForWindow(item.hwndItem).max(96) / 96) as i32;
    if !p.contrast {
        FillRect(dc, &rect, if id == SWITCH { p.panel } else { p.bg });
    }
    let ink = if p.contrast {
        FillRect(
            dc,
            &rect,
            GetSysColorBrush(if pressed || active_nav {
                COLOR_HIGHLIGHT
            } else {
                COLOR_BTNFACE
            }),
        );
        FrameRect(dc, &rect, GetSysColorBrush(COLOR_BTNTEXT));
        GetSysColor(if pressed || active_nav {
            COLOR_HIGHLIGHTTEXT
        } else {
            COLOR_BTNTEXT
        })
    } else if highlighted && !disabled {
        primary(dc, rect, radius, pressed);
        INK
    } else if nav {
        FillRect(dc, &rect, if pressed { p.panel } else { p.bg });
        if active_nav {
            let bar = RECT {
                top: rect.bottom - (radius / 3).max(2),
                ..rect
            };
            fill(dc, &bar, ACCENT);
            LIGHT
        } else {
            SECONDARY
        }
    } else {
        outline(
            dc,
            rect,
            radius,
            if pressed { PANEL } else { RAISED },
            STROKE,
        );
        if disabled {
            MUTED
        } else {
            LIGHT
        }
    };
    let mut buf = [0u16; 128];
    let len = GetWindowTextW(item.hwndItem, buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
    let previous = SelectObject(dc, SendMessageW(item.hwndItem, WM_GETFONT, 0, 0) as HGDIOBJ);
    label(
        dc,
        &buf[..len],
        rect,
        ink,
        DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    if !previous.is_null() {
        SelectObject(dc, previous);
    }
    if item.itemState & (ODS_FOCUS | ODS_NOFOCUSRECT) == ODS_FOCUS {
        InflateRect(&mut rect, -4, -4);
        DrawFocusRect(dc, &rect);
    }
}

unsafe fn combo_item(item: &DRAWITEMSTRUCT, p: Palette) {
    let mut rect = item.rcItem;
    let selected = item.itemState & ODS_SELECTED != 0;
    let dc = item.hDC;
    let ink = if p.contrast {
        FillRect(
            dc,
            &rect,
            GetSysColorBrush(if selected {
                COLOR_HIGHLIGHT
            } else {
                COLOR_WINDOW
            }),
        );
        GetSysColor(if selected {
            COLOR_HIGHLIGHTTEXT
        } else {
            COLOR_WINDOWTEXT
        })
    } else {
        fill(dc, &rect, if selected { STROKE } else { RAISED });
        LIGHT
    };
    if item.itemID != u32::MAX {
        let len = SendMessageW(item.hwndItem, CB_GETLBTEXTLEN, item.itemID as usize, 0);
        if (0..256).contains(&len) {
            let mut buf = [0u16; 256];
            SendMessageW(
                item.hwndItem,
                CB_GETLBTEXT,
                item.itemID as usize,
                buf.as_mut_ptr() as LPARAM,
            );
            rect.left += 6;
            rect.right -= 4;
            let old = SelectObject(dc, SendMessageW(item.hwndItem, WM_GETFONT, 0, 0) as HGDIOBJ);
            label(
                dc,
                &buf[..len as usize],
                rect,
                ink,
                DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            if !old.is_null() {
                SelectObject(dc, old);
            }
        }
    }
    if item.itemState & (ODS_FOCUS | ODS_NOFOCUSRECT) == ODS_FOCUS {
        DrawFocusRect(dc, &item.rcItem);
    }
}

// Paint messages may arrive synchronously while a dialog command owns Ui.
pub unsafe fn dispatch(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> Option<isize> {
    let p = PALETTE.get();
    if p.bg.is_null() {
        return None;
    }
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            parent(h, dc, p);
            EndPaint(h, &ps);
            Some(1)
        }
        WM_PRINTCLIENT => {
            parent(h, w as HDC, p);
            Some(1)
        }
        WM_ERASEBKGND => {
            FillRect(
                w as HDC,
                &bounds(h),
                if p.contrast {
                    GetSysColorBrush(COLOR_WINDOW)
                } else {
                    p.bg
                },
            );
            Some(1)
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLORDLG | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX
            if !p.contrast =>
        {
            let id = GetDlgCtrlID(l as HWND);
            let edit = matches!(msg, WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX);
            let hero = matches!(id, STATUS | REASON);
            let color = if edit {
                RAISED
            } else if hero {
                PANEL
            } else {
                BG
            };
            SetTextColor(
                w as HDC,
                if matches!(
                    id,
                    REASON
                        | SCOPE
                        | NOTICE
                        | PAIRS_LABEL
                        | MODE_LABEL
                        | CHECK_INSTRUCTIONS
                        | STATS
                        | APP_LABEL
                ) {
                    SECONDARY
                } else {
                    LIGHT
                },
            );
            SetBkColor(w as HDC, color);
            Some(
                (if edit {
                    p.field
                } else if hero {
                    p.panel
                } else {
                    p.bg
                }) as isize,
            )
        }
        WM_DRAWITEM if l != 0 => {
            let item = &*(l as *const DRAWITEMSTRUCT);
            if item.CtlType == ODT_COMBOBOX {
                combo_item(item, p);
            } else if item.CtlType == ODT_BUTTON {
                button(item, p);
            } else {
                return None;
            }
            Some(1)
        }
        _ => None,
    }
}

pub unsafe extern "system" fn checkbox(
    h: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    let p = PALETTE.get();
    if p.contrast || p.bg.is_null() || msg != WM_PAINT {
        return DefSubclassProc(h, msg, w, l);
    }
    // Draw the label with our palette and keep the system checkbox role/state.
    let mut ps = PAINTSTRUCT::default();
    let dc = BeginPaint(h, &mut ps);
    let mut rect = bounds(h);
    FillRect(dc, &ps.rcPaint, p.bg);
    let edge = (13 * GetDpiForWindow(h).max(96) / 96) as i32;
    let y = (rect.bottom - edge) / 2;
    let mut check = RECT {
        left: 0,
        top: y,
        right: edge,
        bottom: y + edge,
    };
    let flags = DFCS_BUTTONCHECK
        | if SendMessageW(h, BM_GETCHECK, 0, 0) as u32 == BST_CHECKED {
            DFCS_CHECKED
        } else {
            0
        }
        | if SendMessageW(h, BM_GETSTATE, 0, 0) as u32 & BST_PUSHED != 0 {
            DFCS_PUSHED
        } else {
            0
        };
    DrawFrameControl(dc, &mut check, DFC_BUTTON, flags);
    let mut value = [0u16; 128];
    let len = GetWindowTextW(h, value.as_mut_ptr(), value.len() as i32).max(0) as usize;
    rect.left = edge + edge / 2;
    let prev = SelectObject(dc, SendMessageW(h, WM_GETFONT, 0, 0) as HGDIOBJ);
    label(
        dc,
        &value[..len],
        rect,
        LIGHT,
        DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
    );
    if !prev.is_null() {
        SelectObject(dc, prev);
    }
    if GetFocus() == h {
        DrawFocusRect(dc, &rect);
    }
    EndPaint(h, &ps);
    0
}

pub unsafe fn dispose() {
    let p = PALETTE.replace(Palette::EMPTY);
    let s = SURFACE.replace(Surface::default());
    for object in [p.bg, p.field, p.panel, s.font, s.title] {
        if !object.is_null() {
            DeleteObject(object);
        }
    }
}
