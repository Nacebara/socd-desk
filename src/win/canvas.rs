//! The same 96-DPI display list feeds native window painting and PNG export.
//! GDI+ owns its paths, brushes and fonts. Nothing here runs on an input thread.
use std::{ffi::c_void, os::windows::ffi::OsStrExt, path::Path, ptr::null_mut};
use windows_sys::Win32::{Foundation::RECT, Graphics::Gdi::HBITMAP};
pub const WIDTH: i32 = 760;
pub const HEIGHT: i32 = 580;
type Obj = *mut c_void;
#[repr(C)]
struct Startup {
    version: u32,
    callback: Obj,
    no_thread: i32,
    no_codecs: i32,
}
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
pub fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect {
        x: x as f32,
        y: y as f32,
        w: w as f32,
        h: h as f32,
    }
}
#[repr(C)]
struct Point {
    x: f32,
    y: f32,
}
fn gradient_points(r: &Rect) -> (Point, Point) {
    let mid_x = r.x + r.w / 2.;
    let mid_y = r.y + r.h / 2.;
    let half_span = (r.w + r.h) / 4.;
    (
        Point {
            x: mid_x - half_span,
            y: mid_y - half_span,
        },
        Point {
            x: mid_x + half_span,
            y: mid_y + half_span,
        },
    )
}
#[link(name = "gdiplus")]
extern "system" {
    fn GdiplusStartup(token: *mut usize, input: *const Startup, output: Obj) -> i32;
    fn GdiplusShutdown(token: usize);
    fn GdipCreateBitmapFromScan0(
        w: i32,
        h: i32,
        stride: i32,
        format: i32,
        scan: *const u8,
        img: *mut Obj,
    ) -> i32;
    fn GdipDisposeImage(img: Obj) -> i32;
    fn GdipGetImageGraphicsContext(img: Obj, g: *mut Obj) -> i32;
    fn GdipDeleteGraphics(g: Obj) -> i32;
    fn GdipGraphicsClear(g: Obj, color: u32) -> i32;
    fn GdipSetPageUnit(g: Obj, unit: i32) -> i32;
    fn GdipScaleWorldTransform(g: Obj, x: f32, y: f32, order: i32) -> i32;
    fn GdipTranslateWorldTransform(g: Obj, x: f32, y: f32, order: i32) -> i32;
    fn GdipSetSmoothingMode(g: Obj, m: i32) -> i32;
    fn GdipSetTextRenderingHint(g: Obj, m: i32) -> i32;
    fn GdipCreateSolidFill(argb: u32, b: *mut Obj) -> i32;
    fn GdipCreateLineBrush(
        a: *const Point,
        b: *const Point,
        start: u32,
        end: u32,
        wrap: i32,
        p: *mut Obj,
    ) -> i32;
    fn GdipDeleteBrush(b: Obj) -> i32;
    fn GdipCreatePath(mode: i32, p: *mut Obj) -> i32;
    fn GdipDeletePath(p: Obj) -> i32;
    fn GdipAddPathArc(p: Obj, x: f32, y: f32, w: f32, h: f32, start: f32, sweep: f32) -> i32;
    fn GdipClosePathFigure(p: Obj) -> i32;
    fn GdipFillPath(g: Obj, b: Obj, p: Obj) -> i32;
    fn GdipDrawPath(g: Obj, pen: Obj, p: Obj) -> i32;
    fn GdipCreatePen1(c: u32, width: f32, unit: i32, p: *mut Obj) -> i32;
    fn GdipSetPenDashStyle(p: Obj, style: i32) -> i32;
    fn GdipDeletePen(p: Obj) -> i32;
    fn GdipDrawLine(g: Obj, p: Obj, x: f32, y: f32, x2: f32, y2: f32) -> i32;
    fn GdipDrawArc(g: Obj, p: Obj, x: f32, y: f32, w: f32, h: f32, a: f32, s: f32) -> i32;
    fn GdipCreateFontFamilyFromName(name: *const u16, collection: Obj, family: *mut Obj) -> i32;
    fn GdipDeleteFontFamily(f: Obj) -> i32;
    fn GdipCreateFont(f: Obj, size: f32, style: i32, unit: i32, font: *mut Obj) -> i32;
    fn GdipDeleteFont(f: Obj) -> i32;
    fn GdipCreateStringFormat(flags: i32, language: u16, format: *mut Obj) -> i32;
    fn GdipSetStringFormatAlign(f: Obj, align: i32) -> i32;
    fn GdipSetStringFormatLineAlign(f: Obj, align: i32) -> i32;
    fn GdipSetStringFormatTrimming(f: Obj, trim: i32) -> i32;
    fn GdipDeleteStringFormat(f: Obj) -> i32;
    fn GdipDrawString(
        g: Obj,
        text: *const u16,
        len: i32,
        font: Obj,
        r: *const Rect,
        fmt: Obj,
        b: Obj,
    ) -> i32;
    fn GdipSaveImageToFile(img: Obj, path: *const u16, encoder: *const u8, params: Obj) -> i32;
    fn GdipCreateHBITMAPFromBitmap(img: Obj, h: *mut HBITMAP, bg: u32) -> i32;
    #[cfg(test)]
    fn GdipBitmapGetPixel(img: Obj, x: i32, y: i32, pixel: *mut u32) -> i32;
}
pub const BG: u32 = 0xff0e0f12;
pub const FRAME_BORDER: u32 = 0xff2a2d35;
pub const PANEL: u32 = 0xff16181d;
pub const CARD_BORDER: u32 = 0xff22252c;
pub const RAISED: u32 = 0xff1d2027;
pub const SELECTED_TAB: u32 = 0xff262a33;
pub const LINE: u32 = 0xff2f333c;
pub const TEXT: u32 = 0xfff2f1ee;
pub const SECOND: u32 = 0xffa7a59d;
pub const ORANGE: u32 = 0xfff78b35;
pub const END: u32 = 0xffffb866;
pub const INK: u32 = 0xff1a0f05;
#[derive(Clone, Copy, PartialEq)]
pub enum Fill {
    Solid(u32),
    Accent,
}
#[derive(Clone, PartialEq)]
pub enum Mark {
    Box(Rect, f32, Fill, u32, bool),
    Text(Rect, String, f32, u32, bool, bool),
    Power(Rect, u32),
    Stroke(Rect, u32),
}
impl Mark {
    pub fn pixel_bounds(&self, scale: f32) -> RECT {
        let r = match self {
            Self::Box(r, ..) | Self::Text(r, ..) | Self::Power(r, ..) | Self::Stroke(r, ..) => r,
        };
        // Include antialiasing, the stroke radius and ClearType overhang.
        RECT {
            left: ((r.x - 4.) * scale).floor() as i32,
            top: ((r.y - 4.) * scale).floor() as i32,
            right: ((r.x + r.w + 4.) * scale).ceil() as i32,
            bottom: ((r.y + r.h + 4.) * scale).ceil() as i32,
        }
    }
}
pub struct Session(usize);
impl Session {
    pub fn start() -> Option<Self> {
        let mut t = 0;
        let v = Startup {
            version: 1,
            callback: null_mut(),
            no_thread: 0,
            no_codecs: 0,
        };
        (unsafe { GdiplusStartup(&mut t, &v, null_mut()) } == 0).then(|| Self(t))
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        unsafe { GdiplusShutdown(self.0) }
    }
}
pub struct Bitmap(Obj);
impl Drop for Bitmap {
    fn drop(&mut self) {
        unsafe {
            GdipDisposeImage(self.0);
        }
    }
}
impl Bitmap {
    pub fn png(&self, path: &Path) -> bool {
        // CLSID of the system GDI+ PNG encoder, in Windows GUID byte order.
        let clsid = [
            0x06u8, 0xf4, 0x7c, 0x55, 0x04, 0x1a, 0xd3, 0x11, 0x9a, 0x73, 0, 0, 0xf8, 0x1e, 0xf3,
            0x2e,
        ];
        let w = path
            .as_os_str()
            .encode_wide()
            .chain([0])
            .collect::<Vec<_>>();
        unsafe { GdipSaveImageToFile(self.0, w.as_ptr(), clsid.as_ptr(), null_mut()) == 0 }
    }
    pub fn handle(&self) -> HBITMAP {
        let mut h = null_mut();
        unsafe { GdipCreateHBITMAPFromBitmap(self.0, &mut h, BG) };
        h
    }
}
pub fn bitmap(marks: &[Mark], scale: f32, high: bool) -> Option<Bitmap> {
    rasterize(marks, scale, high, None)
}

pub fn bitmap_region(marks: &[Mark], scale: f32, high: bool, area: RECT) -> Option<Bitmap> {
    rasterize(marks, scale, high, Some(area))
}

fn rasterize(marks: &[Mark], scale: f32, high: bool, area: Option<RECT>) -> Option<Bitmap> {
    let (width, height) = area.map_or(
        (
            (WIDTH as f32 * scale).round() as i32,
            (HEIGHT as f32 * scale).round() as i32,
        ),
        |r| (r.right - r.left, r.bottom - r.top),
    );
    unsafe {
        let mut img = null_mut();
        if GdipCreateBitmapFromScan0(width, height, 0, 0x26200a, std::ptr::null(), &mut img) != 0 {
            return None;
        }
        let img = Bitmap(img);
        let mut g = null_mut();
        if GdipGetImageGraphicsContext(img.0, &mut g) != 0 {
            return None;
        }
        GdipSetPageUnit(g, 2);
        GdipScaleWorldTransform(g, scale, scale, 0);
        if let Some(r) = area {
            // Append a device-pixel translation after the scene's DPI transform.
            if GdipTranslateWorldTransform(g, -(r.left as f32), -(r.top as f32), 1) != 0 {
                GdipDeleteGraphics(g);
                return None;
            }
        }
        GdipSetSmoothingMode(g, 4);
        GdipSetTextRenderingHint(g, 5);
        let color = |c| {
            if !high {
                c
            } else {
                use windows_sys::Win32::Graphics::Gdi::*;
                let index = match c {
                    BG | PANEL | RAISED | SELECTED_TAB | 0xff2a2e38 | 0xff090a0d => COLOR_WINDOW,
                    ORANGE | END => COLOR_HIGHLIGHT,
                    INK => COLOR_HIGHLIGHTTEXT,
                    _ => COLOR_WINDOWTEXT,
                };
                let v = GetSysColor(index);
                0xff000000 | ((v & 255) << 16) | (v & 0xff00) | ((v >> 16) & 255)
            }
        };
        GdipGraphicsClear(g, color(BG));
        let mut family = null_mut();
        for name in ["Segoe UI Variable Text", "Segoe UI", "Tahoma"] {
            if GdipCreateFontFamilyFromName(super::wide(name).as_ptr(), null_mut(), &mut family)
                == 0
            {
                break;
            }
        }
        for m in marks {
            if area.is_some_and(|r| {
                let b = m.pixel_bounds(scale);
                b.left >= r.right || b.right <= r.left || b.top >= r.bottom || b.bottom <= r.top
            }) {
                continue;
            }
            match m {
                Mark::Box(_, _, Fill::Solid(0), 0, _) | Mark::Stroke(_, 0) => {}
                Mark::Box(r, radius, fill, edge, dash) => {
                    let mut p = null_mut();
                    GdipCreatePath(0, &mut p);
                    let d = (radius * 2.).min(r.w).min(r.h).max(0.1);
                    for (x, y, a) in [
                        (r.x, r.y, 180.),
                        (r.x + r.w - d, r.y, 270.),
                        (r.x + r.w - d, r.y + r.h - d, 0.),
                        (r.x, r.y + r.h - d, 90.),
                    ] {
                        GdipAddPathArc(p, x, y, d, d, a, 90.);
                    }
                    GdipClosePathFigure(p);
                    let fill_color = match fill {
                        Fill::Solid(c) => *c,
                        Fill::Accent => ORANGE,
                    };
                    if fill_color != 0 && (!high || fill_color >> 24 == 0xff) {
                        let mut b = null_mut();
                        if *fill == Fill::Accent && !high {
                            let (start, end) = gradient_points(r);
                            GdipCreateLineBrush(&start, &end, ORANGE, END, 0, &mut b);
                        } else {
                            GdipCreateSolidFill(color(fill_color), &mut b);
                        }
                        GdipFillPath(g, b, p);
                        GdipDeleteBrush(b);
                    }
                    if *edge != 0 && (!high || edge >> 24 == 0xff) {
                        let mut pen = null_mut();
                        GdipCreatePen1(
                            color(*edge),
                            if *edge == ORANGE { 2. } else { 1. },
                            2,
                            &mut pen,
                        );
                        if *dash {
                            GdipSetPenDashStyle(pen, 1);
                        }
                        GdipDrawPath(g, pen, p);
                        GdipDeletePen(pen);
                    }
                    GdipDeletePath(p);
                }
                Mark::Text(r, s, size, c, bold, center) => {
                    let mut f = null_mut();
                    if GdipCreateFont(family, *size, i32::from(*bold), 2, &mut f) != 0 {
                        continue;
                    }
                    let mut sf = null_mut();
                    GdipCreateStringFormat(0, 0, &mut sf);
                    GdipSetStringFormatAlign(sf, i32::from(*center));
                    GdipSetStringFormatLineAlign(sf, 1);
                    GdipSetStringFormatTrimming(sf, 3);
                    let mut b = null_mut();
                    if *c == END && !high {
                        let (start, end) = gradient_points(r);
                        GdipCreateLineBrush(&start, &end, ORANGE, END, 0, &mut b);
                    } else {
                        GdipCreateSolidFill(
                            color(if high && *c == END { TEXT } else { *c }),
                            &mut b,
                        );
                    }
                    let w = s.encode_utf16().collect::<Vec<_>>();
                    GdipDrawString(g, w.as_ptr(), w.len() as i32, f, r, sf, b);
                    GdipDeleteBrush(b);
                    GdipDeleteStringFormat(sf);
                    GdipDeleteFont(f);
                }
                Mark::Power(r, c) | Mark::Stroke(r, c) => {
                    let mut p = null_mut();
                    GdipCreatePen1(
                        color(*c),
                        if matches!(m, Mark::Power(..)) {
                            3.5
                        } else {
                            1.5
                        },
                        2,
                        &mut p,
                    );
                    if matches!(m, Mark::Power(..)) {
                        GdipDrawArc(g, p, r.x, r.y + 4., r.w, r.h - 4., -53., 286.);
                        GdipDrawLine(g, p, r.x + r.w / 2., r.y, r.x + r.w / 2., r.y + r.h * 0.50);
                    } else {
                        GdipDrawLine(g, p, r.x, r.y, r.x + r.w, r.y + r.h);
                    }
                    GdipDeletePen(p);
                }
            }
        }
        if !family.is_null() {
            GdipDeleteFontFamily(family);
        }
        GdipDeleteGraphics(g);
        Some(img)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cropped_raster_preserves_the_full_frame_pixels() {
        let _session = Session::start().expect("GDI+");
        let marks = [
            Mark::Box(rect(17, 15, 110, 75), 9., Fill::Solid(PANEL), LINE, false),
            Mark::Box(rect(28, 24, 49, 37), 9., Fill::Accent, LINE, false),
            Mark::Text(rect(29, 24, 47, 36), "W".into(), 17., INK, true, true),
        ];
        let area = RECT {
            left: 31,
            top: 24,
            right: 132,
            bottom: 115,
        };
        for scale in [1., 1.25, 2.] {
            let full = bitmap(&marks, scale, false).unwrap();
            let patch = bitmap_region(&marks, scale, false, area).unwrap();
            for y in (area.top + 3..area.bottom - 3).step_by(2) {
                for x in (area.left + 3..area.right - 3).step_by(2) {
                    let mut expected = 0;
                    let mut actual = 0;
                    unsafe {
                        assert_eq!(GdipBitmapGetPixel(full.0, x, y, &mut expected), 0);
                        assert_eq!(
                            GdipBitmapGetPixel(patch.0, x - area.left, y - area.top, &mut actual),
                            0
                        );
                    }
                    assert_eq!(actual, expected, "pixel ({x}, {y}) at scale {scale}");
                }
            }
        }
    }
}
