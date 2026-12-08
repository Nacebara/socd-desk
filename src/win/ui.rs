use super::{
    canvas, desktop,
    input::{self, Status, Surface, Worker},
    message, module, preview, renders,
    scene::*,
    settings::*,
    wide, Handle,
};
use crate::{
    config::{permitted_scan, Config},
    engine::Mode,
    probe::{Exercise, Received, ResultState},
    runtime::Edge,
};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    mem::size_of,
    path::PathBuf,
    ptr::{null, null_mut},
    sync::atomic::Ordering::Relaxed,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::{Diagnostics::Debug::MessageBeep, Threading::*},
    UI::{Controls::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
};
const CLASS: &str = "SOCDDesk.Main.4";
const TRAY: u32 = WM_APP + 20;
const SHOW: u32 = WM_APP + 21;
const UPDATE: u32 = WM_APP + 64;
const CHECK_TIMER: usize = 1;
const CHECK_DURATION: Duration = Duration::from_secs(10);
struct Ui {
    h: HWND,
    d: Display,
    saved: Config,
    path: PathBuf,
    unwritable: bool,
    worker: Option<Worker>,
    exercise: Exercise,
    check_deadline: Option<Instant>,
    children: BTreeMap<i32, HWND>,
    hot_id: i32,
    hot_ok: bool,
    tray: bool,
    taskbar: u32,
    first: bool,
    from: View,
    stopping: bool,
    keyboard_focus: bool,
    active_preview: bool,
}
thread_local! {static UI:RefCell<Option<Ui>>=const{RefCell::new(None)};}
fn ui<T>(f: impl FnOnce(&mut Ui) -> T) -> Option<T> {
    UI.with(|v| v.try_borrow_mut().ok()?.as_mut().map(f))
}
fn shortcut_name(code: u16) -> String {
    let mut names = Vec::new();
    for (bit, name) in [(2, "Ctrl"), (4, "Alt"), (1, "Shift")] {
        if (code >> 8) & bit != 0 {
            names.push(name.to_owned());
        }
    }
    let vk = code as u8;
    names.push(if (0x70..=0x87).contains(&vk) {
        format!("F{}", vk - 0x6f)
    } else {
        unsafe { key_name(MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_VSC) as u8) }
    });
    names.join(" + ")
}
impl Ui {
    fn note(&mut self, ru: &str, en: &str) {
        self.d.notice = self.d.tr(ru, en).into()
    }
    unsafe fn notify(&mut self, op: u32) {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.h,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: TRAY,
            hIcon: LoadIconW(
                module(),
                if self.d.status == Status::Active {
                    101usize
                } else {
                    102
                } as *const u16,
            ),
            ..Default::default()
        };
        let tip = format!("SOCD Desk · {}", self.d.status_line());
        for (d, c) in data.szTip.iter_mut().take(127).zip(tip.encode_utf16()) {
            *d = c;
        }
        let ok = Shell_NotifyIconW(op, &data) != 0;
        if op == NIM_ADD {
            self.tray = ok;
            if !ok {
                ShowWindow(self.h, SW_SHOW);
            }
        }
    }
    unsafe fn configure(&mut self) {
        let v = match self.d.view {
            View::Home => Surface::Home,
            View::Check => Surface::Check,
            _ => Surface::Settings,
        };
        if let Some(w) = &self.worker {
            w.apply(&self.saved, v);
        }
        self.preview(false);
        self.preview(true);
    }
    unsafe fn preview(&mut self, visible: bool) {
        let active = visible
            && self.d.view == View::Home
            && IsWindowVisible(self.h) != 0
            && IsIconic(self.h) == 0;
        if active != self.active_preview {
            self.active_preview = active;
            preview::subscribe(
                if active { self.h } else { null_mut() },
                self.saved.bindings,
            );
            self.d.down = 0;
            self.d.output = 0;
        }
    }
    fn actions(&self) -> (u8, u8, Mode) {
        let i = self.d.order / 2 * 2 + self.d.order % 2;
        (
            self.saved.bindings.scans[i],
            self.saved.bindings.scans[i ^ 1],
            self.saved.bindings.modes[i / 2],
        )
    }
    fn chain(&self, events: &[Received]) -> Vec<String> {
        events
            .iter()
            .map(|e| {
                format!(
                    "{}{}",
                    unsafe { key_name(e.edge.scan) },
                    if e.edge.up { "↑" } else { "↓" }
                )
            })
            .collect()
    }
    unsafe fn redraw(&mut self) {
        if self.exercise.result != ResultState::Running {
            self.stop_check_timer();
        }
        if IsWindowVisible(self.h) == 0 || IsIconic(self.h) != 0 {
            return;
        }
        self.d.status = if self.worker.is_some() {
            Status::current()
        } else if self.first {
            Status::Starting
        } else {
            Status::Hook
        };
        if self.d.notice.is_empty() && !self.hot_ok {
            self.note(
                "Горячая клавиша недоступна · измените её в настройках",
                "Shortcut unavailable · change it in Settings",
            );
        }
        self.d.names = self.d.cfg.bindings.scans.map(|s| key_name(s));
        self.d.hot_label = shortcut_name(self.d.cfg.hotkey);
        self.d.counters = [
            input::RESETS.load(Relaxed),
            input::INSTALLS.load(Relaxed),
            input::DELIVERY_ERRORS.load(Relaxed),
        ];
        if self.d.view == View::Settings && self.saved.diagnostics {
            let mut v = input::diagnostic_samples();
            v.sort_unstable();
            if !v.is_empty() {
                let i = (v.len() * 99).div_ceil(100) - 1;
                self.d.timing = format!("{:.1} µs", v[i] as f64 * 1e6 / super::frequency() as f64);
            }
        } else {
            self.d.timing = "—".into();
        }
        if self.d.view == View::Check {
            let (a, b, m) = self.actions();
            let mut template = Exercise::default();
            template.start(a, b, m);
            self.d.expected = self.chain(template.expected());
            self.d.received = self.chain(self.exercise.received());
            self.d.result = self.exercise.result;
        }
        self.d.focus = if self.keyboard_focus {
            GetDlgCtrlID(GetFocus())
        } else {
            0
        };
        desktop::draw(self.h, &self.d, &mut self.children);
    }
    unsafe fn visit(&mut self, v: View) {
        self.exercise = Exercise::default();
        self.d.view = v;
        self.d.cfg = self.saved.clone();
        self.d.restricted = !self.saved.apps.is_empty();
        self.d.startup = startup_configured();
        self.d.capture = None;
        self.d.notice.clear();
        self.d.selected_app = 0;
        self.configure();
        self.redraw();
    }
    unsafe fn persist(&mut self, cfg: Config) -> bool {
        if !cfg.valid() {
            self.note(
                "Проверьте сочетание, клавиши и пути.",
                "Check the shortcut, keys and paths.",
            );
            return false;
        }
        let rebind = cfg.hotkey != self.saved.hotkey;
        let new_id = 3 - self.hot_id;
        if rebind && !bind(self.h, new_id, cfg.hotkey) {
            self.note(
                "Эта горячая клавиша недоступна",
                "That shortcut is unavailable",
            );
            return false;
        }
        if self.unwritable || save(&self.path, &cfg).is_err() {
            if rebind {
                UnregisterHotKey(self.h, new_id);
            }
            self.note(
                "Не удалось записать файл настроек",
                "Could not write settings",
            );
            return false;
        }
        if rebind {
            if self.hot_ok {
                UnregisterHotKey(self.h, self.hot_id);
            }
            self.hot_ok = true;
            self.hot_id = new_id;
        }
        self.saved = cfg.clone();
        self.d.cfg = cfg;
        self.configure();
        true
    }
    unsafe fn toggle(&mut self) {
        if self.first {
            return;
        }
        let mut c = self.saved.clone();
        c.enabled = !c.enabled;
        if self.persist(c) {
            if self.saved.enabled {
                if let Some(w) = &mut self.worker {
                    w.restart_observer_if_needed()
                } else {
                    self.worker = Worker::start(&self.saved, self.h, false)
                }
            }
            if self.saved.beep {
                MessageBeep(MB_OK);
            }
            self.exercise.interrupt();
        }
        self.redraw();
    }
    unsafe fn choose_path(&mut self, id: i32) {
        let picked = if id == RUNNING {
            let items = desktop::processes();
            if items.is_empty() {
                self.note("Нет доступных окон", "No available windows");
                None
            } else {
                desktop::choose(self.h, &items).map(|i| items[i].clone())
            }
        } else {
            choose_app(self.h)
        };
        if let Some(p) = picked {
            if !self.d.cfg.apps.iter().any(|e| e.eq_ignore_ascii_case(&p)) {
                self.d.cfg.apps.push(p);
            }
            self.d.restricted = true;
            self.d.selected_app = self.d.cfg.apps.len() - 1;
            if self.d.view == View::Home {
                self.persist(self.d.cfg.clone());
            }
        }
    }
    unsafe fn save_settings(&mut self) {
        let mut c = self.d.cfg.clone();
        if self.d.restricted && c.apps.is_empty() {
            self.note("Сначала добавьте приложение", "Add an application first");
            return;
        }
        if !self.d.restricted {
            c.apps.clear();
        }
        let auto = self.d.startup;
        if self.persist(c) {
            let exe = std::env::current_exe().unwrap_or_default();
            if set_startup(auto, &exe.to_string_lossy()) {
                self.note("Настройки сохранены", "Settings saved")
            } else {
                self.d.startup = startup_configured();
                self.note("Не удалось изменить автозапуск", "Could not change startup");
            }
        }
    }
    unsafe fn action(&mut self, id: i32) {
        match id {
            HOME => self.visit(View::Home),
            TEST => self.visit(View::Check),
            SETTINGS => self.visit(View::Settings),
            MIN => self.hide(false),
            CLOSE => self.hide(true),
            POWER => self.toggle(),
            AXIS..=35 => {
                let mut cfg = self.saved.clone();
                cfg.bindings.modes[((id - AXIS) / 3) as usize] =
                    Mode::from_value(((id - AXIS) % 3) as u16).unwrap();
                self.persist(cfg);
            }
            AUTO => {
                if self.d.view == View::Home {
                    let exe = std::env::current_exe().unwrap_or_default();
                    if !set_startup(!self.d.startup, &exe.to_string_lossy()) {
                        self.note("Не удалось изменить автозапуск", "Could not change startup")
                    }
                    self.d.startup = startup_configured()
                } else {
                    self.d.startup = !self.d.startup
                }
            }
            SOUND => self.d.cfg.beep = !self.d.cfg.beep,
            STRICT_MODE => self.d.cfg.strict_keyboard = !self.d.cfg.strict_keyboard,
            DIAG => self.d.cfg.diagnostics = !self.d.cfg.diagnostics,
            RU | EN => self.d.cfg.english = id == EN,
            GLOBAL => {
                self.d.restricted = false;
                if self.first {
                    self.d.cfg.apps.clear();
                }
            }
            LIMITED => self.d.restricted = true,
            ADD | RUNNING => self.choose_path(id),
            APPLIST => {
                if self.d.view == View::Home {
                    self.visit(View::Settings)
                } else if let Some(i) = desktop::choose(self.h, &self.d.cfg.apps) {
                    self.d.selected_app = i;
                }
            }
            REMOVE => {
                if self.d.selected_app < self.d.cfg.apps.len() {
                    self.d.cfg.apps.remove(self.d.selected_app);
                    self.d.selected_app = 0;
                }
            }
            APPLY => self.save_settings(),
            CANCEL => {
                if self.d.view == View::Hotkey {
                    self.d.capture = None;
                    self.d.view = self.from;
                    self.configure();
                } else {
                    self.visit(View::Settings);
                }
            }
            REMAP..=83 | SHORTCUT => {
                self.from = self.d.view;
                self.d.capture = (id >= REMAP).then(|| (id - REMAP) as usize);
                self.d.view = View::Hotkey;
                self.configure();
            }
            ABOUT => self.visit(View::About),
            LICENSE => {
                let p = std::env::current_exe()
                    .unwrap_or_default()
                    .with_file_name("LICENSE.txt");
                if !desktop::open(self.h, &p.to_string_lossy()) {
                    let license = include_str!("../../LICENSE.txt");
                    message(
                        self.h,
                        license
                            .split("\nThird-party licences:")
                            .next()
                            .unwrap_or(license),
                    );
                }
            }
            FOLDER => {
                if let Some(p) = self.path.parent() {
                    desktop::open(self.h, &p.to_string_lossy());
                }
            }
            RELEASES => {
                desktop::open(self.h, "https://github.com/Nacebara/socd-desk/releases");
            }
            COPY => {
                let msg = format!(
                    "SOCD Desk {} ({})\r\nWindows {}\r\nResets={} installs={} delivery_errors={}",
                    env!("CARGO_PKG_VERSION"),
                    env!("SOCD_BUILD"),
                    desktop::os_version(),
                    self.d.counters[0],
                    self.d.counters[1],
                    self.d.counters[2]
                );
                if desktop::clipboard(self.h, &msg) {
                    self.note("Диагностика скопирована", "Diagnostics copied");
                }
            }
            ELEVATE => {
                if desktop::elevate(self.h) {
                    self.exit()
                } else {
                    self.note(
                        "Повышение прав отменено или недоступно",
                        "Elevation cancelled or unavailable",
                    )
                }
            }
            ORDER => {
                let n = &self.d.names;
                let labels = (0..4)
                    .map(|i| format!("{} → {}", n[i], n[i ^ 1]))
                    .collect::<Vec<_>>();
                if let Some(i) = desktop::choose(self.h, &labels) {
                    self.d.order = i;
                    self.exercise = Exercise::default();
                }
            }
            BEGIN => {
                if self.exercise.result == ResultState::Running {
                    self.exercise.interrupt()
                } else {
                    let (a, b, m) = self.actions();
                    if !matches!(self.d.status, Status::Active | Status::AwaitingInput)
                        && !(m == Mode::Off
                            && matches!(self.d.status, Status::PairsOff | Status::Off))
                    {
                        self.d.notice = self.d.status_line()
                    } else if input::current_down(self.saved.bindings, self.h) != 0 {
                        self.note("Отпустите клавиши пары", "Release the pair keys")
                    } else if SetTimer(self.h, CHECK_TIMER, CHECK_DURATION.as_millis() as u32, None)
                        != 0
                    {
                        self.d.notice.clear();
                        self.check_deadline = Some(Instant::now() + CHECK_DURATION);
                        self.exercise.start(a, b, m);
                    } else {
                        self.note("Не удалось запустить проверку", "Could not start the test");
                    }
                }
            }
            NEXT if self.first => {
                if self.d.page < 2 {
                    self.d.page += 1
                } else {
                    let cfg = self.d.cfg.clone();
                    if self.persist(cfg) {
                        self.first = false;
                        self.worker = Worker::start(&self.saved, self.h, false);
                        self.visit(View::Home);
                    }
                }
            }
            _ => {}
        }
        self.redraw();
    }
    unsafe fn stop_check_timer(&mut self) {
        if self.check_deadline.take().is_some() {
            KillTimer(self.h, CHECK_TIMER);
        }
    }
    unsafe fn hide(&mut self, close: bool) {
        if !self.tray {
            if close {
                self.exit();
            } else {
                self.exercise.interrupt();
                self.stop_check_timer();
                self.preview(false);
                ShowWindow(self.h, SW_MINIMIZE);
            }
            return;
        }
        self.exercise.interrupt();
        self.stop_check_timer();
        ShowWindow(self.h, SW_HIDE);
        self.preview(false);
        if !close {
            return;
        }
        let marker = self.path.with_file_name("tray-hint");
        if !marker.exists() {
            let mut n = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.h,
                uID: 1,
                uFlags: NIF_INFO,
                ..Default::default()
            };
            for (a, b) in n.szInfo.iter_mut().zip(
                self.d
                    .tr(
                        "SOCD Desk в трее. Нажмите значок, чтобы открыть окно.",
                        "SOCD Desk is in the tray. Click the icon to open it.",
                    )
                    .encode_utf16(),
            ) {
                *a = b
            }
            if Shell_NotifyIconW(NIM_MODIFY, &n) != 0 {
                let _ = std::fs::write(marker, b"1");
            }
        }
    }
    unsafe fn visible(&mut self) {
        ShowWindow(self.h, SW_RESTORE);
        SetForegroundWindow(self.h);
        self.preview(true);
        self.redraw();
    }
    unsafe fn exit(&mut self) {
        if self.stopping {
            return;
        }
        self.stopping = true;
        self.stop_check_timer();
        self.preview(false);
        let clean = self.worker.take().is_none_or(|mut w| w.stop());
        self.notify(NIM_DELETE);
        if self.hot_ok {
            UnregisterHotKey(self.h, self.hot_id);
        }
        PostQuitMessage(i32::from(!clean));
    }
    unsafe fn intercept(&mut self, msg: &MSG, extra: usize) -> bool {
        if !matches!(
            msg.message,
            WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP
        ) || GetForegroundWindow() != self.h
        {
            return false;
        }
        let up = matches!(msg.message, WM_KEYUP | WM_SYSKEYUP);
        let scan = ((msg.lParam >> 16) & 255) as u8;
        let ext = msg.lParam & (1 << 24) != 0;
        if self.d.view == View::Hotkey {
            if up {
                return true;
            }
            if msg.wParam == VK_ESCAPE as usize {
                self.action(CANCEL);
                return true;
            }
            if let Some(i) = self.d.capture {
                if !ext
                    && permitted_scan(scan)
                    && !self
                        .saved
                        .bindings
                        .scans
                        .iter()
                        .enumerate()
                        .any(|(j, &k)| i != j && k == scan)
                {
                    let mut cfg = self.saved.clone();
                    cfg.bindings.scans[i] = scan;
                    if self.persist(cfg) {
                        self.visit(View::Home)
                    }
                }
            } else {
                let vk = msg.wParam as u16;
                if !matches!(vk, VK_SHIFT | VK_CONTROL | VK_MENU) {
                    let mut m = 0;
                    for (k, b) in [(VK_SHIFT, 1), (VK_CONTROL, 2), (VK_MENU, 4)] {
                        if GetKeyState(i32::from(k)) < 0 {
                            m |= b;
                        }
                    }
                    if m != 0 {
                        self.d.cfg.hotkey = (m << 8) | vk;
                        if self.from == View::Settings {
                            self.d.view = self.from;
                            self.configure()
                        } else if self.persist(self.d.cfg.clone()) {
                            self.visit(View::Home)
                        }
                    }
                }
            }
            self.redraw();
            return true;
        }
        if msg.wParam == VK_TAB as usize {
            self.keyboard_focus = true;
            PostMessageW(self.h, UPDATE, 0, 0);
        }
        if self.exercise.result == ResultState::Running && !ext {
            let (a, b, _) = self.actions();
            if scan == a || scan == b {
                let repeat = msg.lParam & (1 << 30) != 0;
                let held = self
                    .exercise
                    .received()
                    .iter()
                    .rev()
                    .find(|r| r.edge.scan == scan)
                    .is_some_and(|r| !r.edge.up);
                if up || !repeat || !held || extra == input::OWN {
                    self.exercise.receive(Received {
                        edge: Edge::new(scan, up),
                        from_socd: extra == input::OWN,
                    });
                    self.redraw()
                }
                return true;
            }
        }
        false
    }
}
unsafe extern "system" fn dialog(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> isize {
    match msg {
        WM_PRINTCLIENT if w != 0 => {
            let mut r = RECT::default();
            GetClientRect(h, &mut r);
            desktop::blit(w as HDC, 0, 0, r.right, r.bottom);
            return 1;
        }
        WM_PAINT => {
            let mut p = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut p);
            let mut r = RECT::default();
            GetClientRect(h, &mut r);
            desktop::blit(dc, 0, 0, r.right, r.bottom);
            EndPaint(h, &p);
            return 1;
        }
        WM_DRAWITEM if l != 0 => {
            desktop::paint_child(h, &*(l as *const DRAWITEMSTRUCT));
            return 1;
        }
        WM_ERASEBKGND => return 1,
        WM_NCHITTEST => {
            let mut p = POINT {
                x: i32::from(l as u16 as i16),
                y: i32::from((l >> 16) as u16 as i16),
            };
            ScreenToClient(h, &mut p);
            let d = desktop::dpi(h);
            if p.y >= 0 && p.y < desktop::px(40., d) && p.x < desktop::px(650., d) {
                SetWindowLongPtrW(h, 0, HTCAPTION as isize);
                return 1;
            }
        }
        WM_DPICHANGED if l != 0 => {
            let r = &*(l as *const RECT);
            let d = w as u16 as u32;
            SetWindowPos(
                h,
                null_mut(),
                r.left,
                r.top,
                desktop::px(760., d),
                desktop::px(580., d),
                SWP_NOACTIVATE | SWP_NOZORDER,
            );
            PostMessageW(h, UPDATE, 0, 0);
            return 1;
        }
        WM_QUERYENDSESSION => {
            SetWindowLongPtrW(h, 0, 1);
            return 1;
        }
        _ => {}
    }
    ui(|u| {
        if msg != 0 && u.taskbar == msg {
            u.notify(NIM_ADD);
            return 1;
        }
        match msg {
            WM_INITDIALOG => {
                u.h = h;
                return 0;
            }
            input::STATUS_EVENT => {
                u.d.status = Status::current();
                if u.d.status == Status::Privilege {
                    u.d.elevation_available = true;
                } else if GetForegroundWindow() != u.h {
                    u.d.elevation_available = false;
                }
                if !matches!(
                    u.d.status,
                    Status::Active | Status::AwaitingInput | Status::Off | Status::PairsOff
                ) {
                    u.exercise.interrupt();
                }
                u.redraw();
                if u.tray {
                    u.notify(NIM_MODIFY)
                }
            }
            preview::CHANGED => {
                let (p, o) = preview::value();
                if u.active_preview {
                    u.d.down = p;
                    u.d.output = if u.d.status == Status::Active { o } else { p };
                    u.redraw();
                }
            }
            SHOW => u.visible(),
            UPDATE | WM_THEMECHANGED | WM_SETTINGCHANGE | WM_INPUTLANGCHANGE => u.redraw(),
            WM_ACTIVATE if w & 65535 == WA_INACTIVE as usize => {
                u.exercise.interrupt();
                u.redraw()
            }
            WM_HOTKEY if w == u.hot_id as usize => u.toggle(),
            WM_CLOSE => u.hide(true),
            WM_ENDSESSION if w != 0 => u.exit(),
            WM_SIZE if w == SIZE_MINIMIZED as usize && u.tray => u.hide(false),
            WM_TIMER if w == CHECK_TIMER => {
                if u.check_deadline
                    .is_some_and(|deadline| Instant::now() >= deadline)
                {
                    u.exercise.interrupt();
                    u.note("Время вышло. Начните заново.", "Time is up. Start again.");
                    u.redraw();
                }
            }
            TRAY => match l as u32 {
                WM_LBUTTONUP => u.visible(),
                WM_RBUTTONUP | WM_CONTEXTMENU => {
                    SetForegroundWindow(h);
                    let names = vec![
                        u.d.tr("Открыть", "Open").into(),
                        if u.saved.enabled {
                            u.d.tr("Выключить", "Turn off")
                        } else {
                            u.d.tr("Включить", "Turn on")
                        }
                        .into(),
                        u.d.tr("Настройки", "Settings").into(),
                        u.d.tr("Выход", "Exit").into(),
                    ];
                    match desktop::choose(h, &names) {
                        Some(0) => u.visible(),
                        Some(1) => u.toggle(),
                        Some(2) => {
                            u.visible();
                            if !u.first {
                                u.visit(View::Settings)
                            }
                        }
                        Some(3) => u.exit(),
                        _ => {}
                    }
                    PostMessageW(h, WM_NULL, 0, 0);
                }
                _ => {}
            },
            WM_COMMAND => {
                let id = (w & 65535) as i32;
                if w >> 16 != 0 {
                    return 0;
                }
                if id == IDCANCEL {
                    if u.d.view == View::Hotkey {
                        u.action(CANCEL)
                    } else {
                        u.hide(true)
                    }
                } else if id == IDOK {
                    let focus = GetDlgCtrlID(GetFocus());
                    if u.children.contains_key(&focus) {
                        u.action(focus)
                    }
                } else if u.children.contains_key(&id) {
                    if GetKeyState(i32::from(VK_LBUTTON)) < 0 {
                        u.keyboard_focus = false;
                    }
                    u.action(id);
                }
            }
            _ => return 0,
        }
        1
    })
    .unwrap_or(0)
}
pub fn instance() -> Option<(Handle, bool)> {
    unsafe {
        let h = Handle(CreateMutexW(null(), 0, wide("Local\\SOCDDesk.v2").as_ptr()));
        let exists = GetLastError() == ERROR_ALREADY_EXISTS;
        (!h.0.is_null()).then_some((h, exists))
    }
}
pub fn after_parent(pid: u32) -> i32 {
    unsafe {
        let h = Handle(OpenProcess(0x00100000, 0, pid));
        if !h.0.is_null() && WaitForSingleObject(h.0, 8000) != WAIT_OBJECT_0 {
            return 2;
        }
    }
    run(false)
}
pub fn run(tray_only: bool) -> i32 {
    unsafe {
        let Some((_lock, exists)) = instance() else {
            return 2;
        };
        let name = wide(CLASS);
        if exists {
            for _ in 0..45 {
                let h = FindWindowW(name.as_ptr(), null());
                if !h.is_null() {
                    let mut pid = 0;
                    GetWindowThreadProcessId(h, &mut pid);
                    AllowSetForegroundWindow(pid);
                    return i32::from(PostMessageW(h, SHOW, 0, 0) == 0);
                }
                std::thread::sleep(Duration::from_millis(30));
            }
            return 2;
        }
        let Some(_session) = canvas::Session::start() else {
            message(null_mut(), "GDI+ unavailable");
            return 2;
        };
        let path = app_data().map(|p| {
            let _ = std::fs::create_dir_all(&p);
            p.join("settings.ini")
        });
        let first = path
            .as_ref()
            .is_some_and(|p| matches!(p.try_exists(), Ok(false)));
        let (cfg, notice, unwritable) = match path.as_deref().map(load).unwrap_or(Loaded::Blocked) {
            Loaded::Good(c) => (c, "", false),
            Loaded::Recovered => (
                Config {
                    enabled: false,
                    ..Default::default()
                },
                "Сохранена копия повреждённых настроек / Backup created",
                false,
            ),
            Loaded::Blocked => (
                Config {
                    enabled: false,
                    ..Default::default()
                },
                "Настройки недоступны / Settings unavailable",
                true,
            ),
        };
        let first = first && !unwritable;
        let class = WNDCLASSW {
            lpfnWndProc: Some(DefDlgProcW),
            cbWndExtra: DLGWINDOWEXTRA as i32,
            hInstance: module(),
            lpszClassName: name.as_ptr(),
            hIcon: LoadIconW(module(), 101usize as *const u16),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return 2;
        }
        let mut d = renders::initial(cfg.clone());
        d.notice = notice.into();
        d.restricted = !cfg.apps.is_empty();
        d.startup = startup_configured();
        if first {
            d.view = View::Welcome
        }
        UI.replace(Some(Ui {
            h: null_mut(),
            d,
            saved: cfg,
            path: path.unwrap_or_default(),
            unwritable,
            worker: None,
            exercise: Exercise::default(),
            check_deadline: None,
            children: BTreeMap::new(),
            hot_id: 1,
            hot_ok: false,
            tray: false,
            taskbar: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
            first,
            from: View::Home,
            stopping: false,
            keyboard_focus: false,
            active_preview: false,
        }));
        let h = CreateDialogParamW(
            module(),
            103usize as *const u16,
            null_mut(),
            Some(dialog),
            0,
        );
        if h.is_null() {
            UI.replace(None);
            UnregisterClassW(name.as_ptr(), module());
            return 2;
        }
        SetWindowLongPtrW(
            h,
            GWL_STYLE,
            (GetWindowLongPtrW(h, GWL_STYLE) as u32 & !WS_CAPTION) as isize,
        );
        let dpi = desktop::dpi(h);
        let (width, height) = (desktop::px(760., dpi), desktop::px(580., dpi));
        let mut work = RECT::default();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut work as *mut RECT).cast(), 0);
        SetWindowPos(
            h,
            null_mut(),
            work.left + ((work.right - work.left - width) / 2).max(0),
            work.top + ((work.bottom - work.top - height) / 2).max(0),
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
        ui(|u| {
            u.hot_ok = bind(h, 1, u.saved.hotkey);
            if !u.hot_ok {
                u.note("Горячая клавиша недоступна", "Shortcut unavailable");
            }
            if !first {
                u.worker = Worker::start(&u.saved, h, false);
            }
            u.notify(NIM_ADD);
            if first || !tray_only || !u.tray || !u.d.notice.is_empty() {
                u.visible();
            }
        });
        let mut msg = MSG::default();
        let code = loop {
            let rc = GetMessageW(&mut msg, null_mut(), 0, 0);
            if rc <= 0 {
                break if rc < 0 { 2 } else { msg.wParam as i32 };
            }
            let extra = GetMessageExtraInfo() as usize;
            if !ui(|u| u.intercept(&msg, extra)).unwrap_or(false) && IsDialogMessageW(h, &msg) == 0
            {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        };
        ui(|u| u.exit());
        DestroyWindow(h);
        UI.replace(None);
        desktop::release();
        UnregisterClassW(name.as_ptr(), module());
        code
    }
}
