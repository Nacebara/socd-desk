use super::{
    canvas, desktop,
    input::{self, Status, Surface, Worker},
    message, module, preview, renders,
    scene::*,
    settings::*,
    tray::{Event as TrayEvent, Tray},
    wide, Handle,
};
use crate::{
    config::{permitted_scan, Config, Scope},
    engine::Mode,
    probe::{Exercise, Received, ResultState},
    runtime::{Bindings, Edge},
};
use std::{
    cell::RefCell,
    mem::size_of,
    path::PathBuf,
    ptr::{null, null_mut},
    sync::atomic::Ordering::Relaxed,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Globalization::GetUserDefaultUILanguage,
    Graphics::Gdi::*,
    System::{Diagnostics::Debug::MessageBeep, Threading::*},
    UI::{Controls::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};
const CLASS: &str = "SOCDDesk.Main.4";
const TRAY: u32 = WM_APP + 20;
const SHOW: u32 = WM_APP + 21;
const UPDATE: u32 = WM_APP + 64;
const CHECK_TIMER: usize = 1;
const NAV_TIMER: usize = 2;
const CHECK_DURATION: Duration = Duration::from_secs(10);
const NAV_DURATION: Duration = Duration::from_millis(140);

struct NavMotion {
    from: (f32, f32),
    to: (f32, f32),
    start: Instant,
}

struct SettingsDraft {
    original: Config,
    edited: Config,
}

struct Ui {
    h: HWND,
    d: Display,
    saved: Config,
    settings_draft: Option<SettingsDraft>,
    startup_edit: Option<bool>,
    path: PathBuf,
    unwritable: bool,
    worker: Option<Worker>,
    exercise: Exercise,
    check_deadline: Option<Instant>,
    controls: desktop::Controls,
    nav_motion: Option<NavMotion>,
    pointer_window: HWND,
    hot_id: i32,
    hot_ok: bool,
    tray: Tray,
    taskbar: u32,
    first: bool,
    from: View,
    stopping: bool,
    keyboard_focus: bool,
    preview_bindings: Option<Bindings>,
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

    unsafe fn refresh_startup(&mut self) {
        let state = startup_state();
        let edit = if self.d.view == View::Settings {
            self.startup_edit
        } else {
            None
        };
        self.d.startup = edit.unwrap_or(state == Startup::Current);
        if edit.is_none() && state == Startup::Other && self.d.notice.is_empty() {
            self.note(
                "Автозапуск указывает на другой EXE",
                "Startup points to a different executable",
            );
        }
    }
    fn tray_tip(&self) -> String {
        format!("SOCD Desk · {}", self.d.status_line())
    }
    unsafe fn add_tray(&mut self) {
        let tip = self.tray_tip();
        if !self.tray.add(self.h, TRAY, self.d.status, &tip) {
            ShowWindow(self.h, SW_SHOW);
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
        self.preview(true);
    }
    unsafe fn preview(&mut self, visible: bool) {
        let active = visible
            && self.d.view == View::Home
            && IsWindowVisible(self.h) != 0
            && IsIconic(self.h) == 0;
        let bindings = active.then_some(self.saved.bindings);
        if bindings != self.preview_bindings {
            self.preview_bindings = bindings;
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
        self.d.settings_dirty = self.d.view == View::Settings
            && (self.d.cfg != self.saved || self.startup_edit.is_some());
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
        desktop::draw(self.h, &self.d, &mut self.controls);
    }
    unsafe fn visit(&mut self, v: View) {
        if self.d.view == v {
            return;
        }
        if self.d.view == View::Settings {
            self.settings_draft = (self.d.cfg != self.saved).then(|| SettingsDraft {
                original: self.saved.clone(),
                edited: self.d.cfg.clone(),
            });
        }
        let last = self.d.nav_indicator.or_else(|| self.d.view.indicator());
        self.finish_nav();
        self.d.pointer = None;
        self.pointer_window = null_mut();
        if let (Some(from), Some(to)) = (last, v.indicator()) {
            if from != to
                && IsWindowVisible(self.h) != 0
                && IsIconic(self.h) == 0
                && desktop::animations()
                && SetTimer(self.h, NAV_TIMER, 15, None) != 0
            {
                self.d.nav_indicator = Some(from);
                self.nav_motion = Some(NavMotion {
                    from,
                    to,
                    start: Instant::now(),
                });
            }
        }
        self.exercise = Exercise::default();
        self.d.view = v;
        self.d.cfg = if v == View::Settings {
            self.settings_draft.take().map_or_else(
                || self.saved.clone(),
                |draft| {
                    self.saved
                        .with_settings_edits(&draft.original, &draft.edited)
                },
            )
        } else {
            self.saved.clone()
        };
        self.d.capture = None;
        self.d.notice.clear();
        self.refresh_startup();
        self.d.selected_app = 0;
        self.configure();
    }
    unsafe fn finish_nav(&mut self) {
        if self.nav_motion.take().is_some() {
            KillTimer(self.h, NAV_TIMER);
        }
        self.d.nav_indicator = None;
    }
    unsafe fn step_nav(&mut self) {
        let Some(motion) = &self.nav_motion else {
            return;
        };
        let elapsed = motion.start.elapsed();
        if IsWindowVisible(self.h) == 0 || IsIconic(self.h) != 0 {
            self.finish_nav();
            return;
        }
        if elapsed >= NAV_DURATION {
            self.finish_nav();
        } else {
            let t = elapsed.as_secs_f32() / NAV_DURATION.as_secs_f32();
            let eased = 1. - (1. - t).powi(3);
            self.d.nav_indicator = Some((
                motion.from.0 + (motion.to.0 - motion.from.0) * eased,
                motion.from.1 + (motion.to.1 - motion.from.1) * eased,
            ));
        }
        desktop::draw(self.h, &self.d, &mut self.controls);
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
        let draft = (self.d.view == View::Settings
            || (self.d.view == View::Hotkey && self.from == View::Settings))
            .then(|| self.d.cfg.clone());
        let stopping = !c.enabled;
        let persisted = self.persist(c);
        if persisted || stopping {
            if !persisted {
                // A read-only or removed settings file must never trap the hook on.
                self.saved.enabled = false;
                self.d.cfg.enabled = false;
                self.configure();
            }
            if let Some(mut draft) = draft {
                draft.enabled = self.saved.enabled;
                self.d.cfg = draft;
            }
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
            let mut cfg = self.d.cfg.clone();
            cfg.scope = Scope::Selected;
            let selected = cfg.apps.iter().position(|e| e.eq_ignore_ascii_case(&p));
            let selected = selected.unwrap_or_else(|| {
                cfg.apps.push(p);
                cfg.apps.len() - 1
            });
            if self.d.view == View::Home {
                if !self.persist(cfg) {
                    return;
                }
            } else {
                self.d.cfg = cfg;
            }
            self.d.selected_app = selected;
        }
    }
    unsafe fn save_settings(&mut self) {
        if self.persist(self.d.cfg.clone()) {
            let startup_ok = self.startup_edit.take().is_none_or(|desired| {
                let current = startup_state() == Startup::Current;
                desired == current || set_startup(desired)
            });
            if startup_ok {
                self.note("Настройки сохранены", "Settings saved")
            } else {
                self.note("Не удалось изменить автозапуск", "Could not change startup");
            }
            self.refresh_startup();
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
                    if set_startup(startup_state() != Startup::Current) {
                        self.d.notice.clear();
                    } else {
                        self.note("Не удалось изменить автозапуск", "Could not change startup")
                    }
                    self.refresh_startup();
                } else {
                    self.d.startup = !self.d.startup;
                    let current = startup_state() == Startup::Current;
                    self.startup_edit = (self.d.startup != current).then_some(self.d.startup);
                }
            }
            SOUND => self.d.cfg.beep = !self.d.cfg.beep,
            STRICT_MODE => self.d.cfg.strict_keyboard = !self.d.cfg.strict_keyboard,
            DIAG => self.d.cfg.diagnostics = !self.d.cfg.diagnostics,
            RU | EN => self.d.cfg.english = id == EN,
            GLOBAL => self.d.cfg.scope = Scope::Everywhere,
            LIMITED => self.d.cfg.scope = Scope::Selected,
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
                } else if self.d.view == View::Settings {
                    self.d.cfg = self.saved.clone();
                    self.startup_edit = None;
                    self.d.selected_app = 0;
                    self.d.notice.clear();
                    self.refresh_startup();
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
                if let Some(url) = RELEASE_URL {
                    desktop::open(self.h, url);
                }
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
        self.finish_nav();
        self.d.pointer = None;
        self.pointer_window = null_mut();
        if !self.tray.present() {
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
        let marker = self.path.with_file_name("tray-hint");
        if !marker.exists() {
            let hint = self.d.tr(
                "SOCD Desk в трее. Нажмите значок, чтобы открыть окно.",
                "SOCD Desk is in the tray. Click the icon to open it.",
            );
            if self.tray.hint(self.h, hint) {
                let _ = std::fs::write(marker, b"1");
            }
        }
    }
    unsafe fn visible(&mut self) {
        ShowWindow(self.h, SW_RESTORE);
        desktop::fit(self.h, desktop::dpi(self.h), None, false);
        SetForegroundWindow(self.h);
        self.preview(true);
        self.redraw();
    }
    unsafe fn exit(&mut self) {
        if self.stopping {
            return;
        }
        self.stopping = true;
        self.finish_nav();
        self.stop_check_timer();
        self.preview(false);
        let clean = self.worker.take().is_none_or(|mut w| w.stop());
        self.tray.delete(self.h);
        if self.hot_ok {
            UnregisterHotKey(self.h, self.hot_id);
        }
        PostQuitMessage(i32::from(!clean));
    }
    unsafe fn intercept(&mut self, msg: &MSG, extra: usize) -> bool {
        if msg.message == WM_LBUTTONDOWN
            && self.keyboard_focus
            && (msg.hwnd == self.h || GetParent(msg.hwnd) == self.h)
        {
            self.keyboard_focus = false;
            PostMessageW(self.h, UPDATE, 0, 0);
        }
        if matches!(
            msg.message,
            WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MOUSELEAVE
        ) {
            self.pointer_event(msg);
        }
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
                        let hotkey = (m << 8) | vk;
                        self.d.cfg.hotkey = hotkey;
                        if hotkey == self.saved.hotkey && !self.hot_ok {
                            self.hot_ok = bind(self.h, self.hot_id, hotkey);
                            if self.hot_ok {
                                self.d.notice.clear();
                            }
                        }
                        if self.from == View::Settings {
                            self.d.view = self.from;
                            self.configure()
                        } else if hotkey == self.saved.hotkey || self.persist(self.d.cfg.clone()) {
                            self.visit(View::Home)
                        }
                    }
                }
            }
            self.redraw();
            return true;
        }
        if msg.message == WM_KEYDOWN && msg.wParam == VK_TAB as usize {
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

    unsafe fn pointer_event(&mut self, msg: &MSG) {
        let next = if msg.message == WM_MOUSELEAVE {
            if self.pointer_window != msg.hwnd {
                return;
            }
            None
        } else if GetParent(msg.hwnd) == self.h {
            let id = GetDlgCtrlID(msg.hwnd);
            let pressed = msg.message == WM_LBUTTONDOWN
                || (msg.message == WM_MOUSEMOVE && msg.wParam & 1 != 0);
            self.controls.contains(id).then_some((id, pressed))
        } else {
            None
        };
        if next == self.d.pointer {
            return;
        }
        if next.is_some() && self.pointer_window != msg.hwnd {
            let mut leave = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: msg.hwnd,
                dwHoverTime: 0,
            };
            if TrackMouseEvent(&mut leave) == 0 {
                return;
            }
        }
        self.pointer_window = if next.is_some() { msg.hwnd } else { null_mut() };
        self.d.pointer = next;
        desktop::draw(self.h, &self.d, &mut self.controls);
    }
}
unsafe extern "system" fn dialog(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> isize {
    match msg {
        WM_PRINTCLIENT if w != 0 => {
            let mut r = RECT::default();
            GetClientRect(h, &mut r);
            desktop::blit(w as HDC, r, POINT::default());
            return 1;
        }
        WM_PAINT => {
            let mut p = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut p);
            desktop::blit(
                dc,
                p.rcPaint,
                POINT {
                    x: p.rcPaint.left,
                    y: p.rcPaint.top,
                },
            );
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
            let d = desktop::client_scale(h);
            if p.y >= 0 && p.y < desktop::px(40., d) && p.x < desktop::px(650., d) {
                SetWindowLongPtrW(h, 0, HTCAPTION as isize);
                return 1;
            }
        }
        WM_DPICHANGED if l != 0 => {
            desktop::fit(h, w as u16 as u32, Some(*(l as *const RECT)), false);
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
            u.add_tray();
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
                if u.preview_bindings.is_some() {
                    let (physical, output) = preview::value();
                    u.d.down = physical;
                    u.d.output = if u.d.status == Status::Active {
                        output
                    } else {
                        physical
                    };
                }
                if !matches!(
                    u.d.status,
                    Status::Active | Status::AwaitingInput | Status::Off | Status::PairsOff
                ) {
                    u.exercise.interrupt();
                }
                u.redraw();
                u.tray.modify(h, TRAY, u.d.status, &u.tray_tip());
            }
            preview::CHANGED => {
                let (p, o) = preview::value();
                if u.preview_bindings.is_some() {
                    u.d.down = p;
                    u.d.output = if u.d.status == Status::Active { o } else { p };
                    u.redraw();
                }
            }
            SHOW => u.visible(),
            UPDATE | WM_INPUTLANGCHANGE => u.redraw(),
            WM_THEMECHANGED | WM_SYSCOLORCHANGE | WM_SETTINGCHANGE | WM_DISPLAYCHANGE => {
                desktop::frame_style(h);
                if !desktop::animations() {
                    u.finish_nav();
                }
                desktop::release();
                if IsWindowVisible(h) != 0 && IsIconic(h) == 0 {
                    desktop::fit(h, desktop::dpi(h), None, false);
                    u.redraw();
                }
            }
            WM_EXITSIZEMOVE => {
                desktop::fit(h, desktop::dpi(h), None, false);
                u.redraw();
            }
            WM_ACTIVATE if w & 65535 == WA_INACTIVE as usize => {
                u.exercise.interrupt();
                u.redraw()
            }
            WM_HOTKEY if w == u.hot_id as usize => u.toggle(),
            WM_CLOSE => u.hide(true),
            WM_ENDSESSION if w != 0 => u.exit(),
            WM_SIZE if w == SIZE_MINIMIZED as usize && u.tray.present() => u.hide(false),
            WM_TIMER if w == CHECK_TIMER => {
                if u.check_deadline
                    .is_some_and(|deadline| Instant::now() >= deadline)
                {
                    u.exercise.interrupt();
                    u.note("Время вышло. Начните заново.", "Time is up. Start again.");
                    u.redraw();
                }
            }
            WM_TIMER if w == NAV_TIMER => u.step_nav(),
            TRAY => match u.tray.event(h, l) {
                Some(TrayEvent::Open) => u.visible(),
                Some(TrayEvent::Menu(point)) => {
                    SetForegroundWindow(h);
                    match desktop::popup(h, &u.d.tray_labels(), point) {
                        Some(0) => u.visible(),
                        Some(1) => u.toggle(),
                        Some(2) => {
                            u.visible();
                            if !u.first {
                                u.visit(View::Settings);
                                u.redraw();
                            }
                        }
                        Some(3) => u.exit(),
                        _ => u.tray.restore_focus(h),
                    }
                    PostMessageW(h, WM_NULL, 0, 0);
                }
                None => {}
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
                    if u.controls.contains(focus) {
                        u.action(focus)
                    }
                } else if u.controls.contains(id) {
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
        let (mut cfg, notice, unwritable) =
            match path.as_deref().map(load).unwrap_or(Loaded::Blocked) {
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
        if first {
            cfg.english = GetUserDefaultUILanguage() & 0x03ff != 0x19;
        }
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
        if first {
            d.view = View::Welcome
        }
        UI.replace(Some(Ui {
            h: null_mut(),
            d,
            saved: cfg,
            settings_draft: None,
            startup_edit: None,
            path: path.unwrap_or_default(),
            unwritable,
            worker: None,
            exercise: Exercise::default(),
            check_deadline: None,
            controls: desktop::Controls::default(),
            nav_motion: None,
            pointer_window: null_mut(),
            hot_id: 1,
            hot_ok: false,
            tray: Tray::default(),
            taskbar: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
            first,
            from: View::Home,
            stopping: false,
            keyboard_focus: false,
            preview_bindings: None,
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
        desktop::fit(h, desktop::dpi(h), None, true);
        desktop::frame_style(h);
        ui(|u| {
            u.refresh_startup();
            u.hot_ok = bind(h, 1, u.saved.hotkey);
            if !u.hot_ok {
                u.note("Горячая клавиша недоступна", "Shortcut unavailable");
            }
            if !first {
                u.worker = Worker::start(&u.saved, h, false);
            }
            u.add_tray();
            if first || !tray_only || !u.tray.present() || !u.d.notice.is_empty() {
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
