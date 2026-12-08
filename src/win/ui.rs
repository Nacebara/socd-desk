use super::{
    frequency,
    input::{self, Status, Surface, Worker, STATUS_EVENT},
    layout::*,
    message, module, paint,
    settings::{self, Loaded, *},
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
    fs,
    mem::size_of,
    path::PathBuf,
    ptr::{null, null_mut},
    sync::atomic::Ordering::Relaxed,
    thread,
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::{InvalidateRect, ScreenToClient},
    System::{Diagnostics::Debug::MessageBeep, Threading::*},
    UI::{Controls::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
};

const MAIN_CLASS: &str = "SOCDDesk.Main.4";
const INSTANCE: &str = "Local\\SOCDDesk.v2";
const TRAY: u32 = WM_APP + 20;
const SHOW: u32 = WM_APP + 21;
const DPI_REFRESH: u32 = WM_APP + 22;
const OPEN_PICKER: u32 = WM_APP + 23;
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;

struct Ui {
    h: HWND,
    cfg: Config,
    draft_keys: [u8; 4],
    worker: Option<Worker>,
    path: PathBuf,
    exe: String,
    view: View,
    exercise: Exercise,
    exercise_note: String,
    storage_blocked: bool,
    notice: String,
    capture: Option<usize>,
    hotkey_id: i32,
    hot_registered: bool,
    tray: bool,
    tray_v4: bool,
    taskbar_message: u32,
    stopping: bool,
    settings_positions: Option<[Position; 22]>,
    scroll_max: i32,
    scroll_offset: i32,
}

impl Ui {
    fn tr<'a>(&self, ru: &'a str, en: &'a str) -> &'a str {
        if self.cfg.english {
            en
        } else {
            ru
        }
    }
    fn status(&self) -> Status {
        if self.worker.is_some() {
            Status::current()
        } else {
            Status::Hook
        }
    }
    fn mode(&self, mode: Mode) -> &str {
        match mode {
            Mode::Last => self.tr("Последняя нажатая", "Last key wins"),
            Mode::Neutral => self.tr("Нейтраль при перекрытии", "Neutral on overlap"),
            Mode::Off => self.tr("Без обработки", "Off"),
        }
    }

    fn status_text(&self) -> (&str, String) {
        let status = self.status();
        let title = match status {
            Status::Active => self.tr("Активно", "Active"),
            Status::Off | Status::PairsOff => self.tr("Выключено", "Off"),
            Status::Starting => self.tr("Подключение", "Connecting"),
            Status::AwaitingInput => self.tr("Ожидает ввода", "Waiting for input"),
            _ => self.tr("Пауза", "Paused"),
        };
        let reason = match status {
            Status::Starting => self.tr(
                "Подключается обработчик ввода",
                "Starting the input handler",
            ),
            Status::AwaitingInput => self.tr(
                "Нажмите любую клавишу для проверки обработчика",
                "Press any key to confirm keyboard processing",
            ),
            Status::Active => self.tr("Клавиши обрабатываются", "Processing keyboard input"),
            Status::Off => self.tr("Клавиши работают как обычно", "Keys work as usual"),
            Status::PairsOff => self.tr(
                "Выберите режим хотя бы для одной пары",
                "Enable at least one pair in Settings",
            ),
            Status::Outside => self.tr(
                "Переключитесь в приложение из списка",
                "Switch to an application in your list",
            ),
            Status::Settings => self.tr(
                "Клавиши работают как обычно в настройках",
                "Keys work as usual in Settings",
            ),
            Status::Privilege => self.tr(
                "Для текущего окна недоступна обработка по правам",
                "Input processing is unavailable at this window’s privilege level",
            ),
            Status::Desktop => self.tr(
                "Текущий рабочий стол или сеанс недоступен",
                "The current desktop or session is unavailable",
            ),
            Status::NoKeyboard => self.tr("Подключите клавиатуру", "Connect a keyboard"),
            Status::Multiple => self.tr(
                "Снимите «Требовать одну клавиатуру» в настройках.",
                "Turn off “Require a single keyboard” in Settings.",
            ),
            Status::SharedKey => self.tr(
                "Отпустите клавиши пар на обеих клавиатурах.",
                "Release the pair keys on both keyboards.",
            ),
            Status::Monitoring => self.tr(
                "Windows не предоставила доступ к контролю клавиатуры",
                "Keyboard monitoring is unavailable",
            ),
            Status::Held => self.tr(
                "Отпустите клавиши обеих пар",
                "Release the keys in both pairs",
            ),
            Status::Delivery => self.tr(
                "Отпустите клавиши, затем выключите и включите Snap Tap",
                "Release the keys, then turn Snap Tap off and on",
            ),
            Status::Hook => self.tr(
                "Обработчик ввода недоступен",
                "The input handler is unavailable",
            ),
            Status::Remote => self.tr(
                "В удалённом сеансе нельзя проверить клавиатуры",
                "Keyboard detection is unavailable in this remote session",
            ),
        };
        let count = input::KEYBOARDS.load(Relaxed);
        if status == Status::Active && count > 1 {
            let text = if self.cfg.english {
                format!("All keyboards · {count} interfaces")
            } else {
                format!("Все клавиатуры · интерфейсов {count}")
            };
            return (title, text);
        }
        (title, reason.to_owned())
    }

    fn surface(&self) -> Surface {
        match self.view {
            View::Home => Surface::Home,
            View::Settings => Surface::Settings,
            View::Check => Surface::Check,
        }
    }

    unsafe fn publish(&self) {
        if let Some(worker) = &self.worker {
            worker.apply(&self.cfg, self.surface());
        }
    }

    unsafe fn refresh_home(&self) {
        let (status, reason) = self.status_text();
        text(self.h, STATUS, status);
        text(self.h, REASON, &reason);
        text(
            self.h,
            SWITCH,
            if self.cfg.enabled {
                self.tr("Выключить", "Turn off")
            } else {
                self.tr("Включить", "Turn on")
            },
        );
        text(self.h, PAIRS_LABEL, self.tr("Клавиши", "Keys"));
        text(self.h, MODE_LABEL, self.tr("Режим пары", "Pair mode"));
        for (i, id) in [MODE_SUM1, MODE_SUM2].into_iter().enumerate() {
            text(self.h, id, self.mode(self.cfg.bindings.modes[i]));
        }
        let scope = if self.cfg.apps.is_empty() {
            self.tr(
                "Приложения · все обычные окна",
                "Applications · all standard windows",
            )
            .to_owned()
        } else {
            format!(
                "{} {}",
                self.tr(
                    "Область действия · приложений",
                    "Scope · selected applications"
                ),
                self.cfg.apps.len()
            )
        };
        text(self.h, SCOPE, &scope);
        text(self.h, NOTICE, &self.notice);
    }

    unsafe fn refresh_paint(&self) {
        let keys = self.cfg.bindings.scans.map(|s| key_name(s));
        let (a, b, _) = self.choice();
        let check_keys = [a, b].map(|scan| {
            let down = self.exercise.result == ResultState::Running
                && self
                    .exercise
                    .received()
                    .iter()
                    .rfind(|event| event.edge.scan == scan)
                    .is_some_and(|event| !event.edge.up);
            (key_name(scan), down)
        });
        paint::refresh(
            self.h,
            self.view,
            keys,
            self.status(),
            check_keys,
            self.exercise.result == ResultState::Running,
        );
    }
    unsafe fn redraw(&self) {
        match self.view {
            View::Home => self.refresh_home(),
            View::Check => self.refresh_check(),
            View::Settings => {}
        }
        self.refresh_paint();
    }

    unsafe fn show_view(&mut self, view: View) {
        self.exercise.interrupt();
        self.view = view;
        self.capture = None;
        self.exercise_note.clear();
        self.scroll_offset = 0;
        self.publish();
        for (id, value) in [
            (NAV_HOME, self.tr("Главная", "Home")),
            (NAV_CHECK, self.tr("Проверка", "Test")),
            (NAV_SETTINGS, self.tr("Настройки", "Settings")),
        ] {
            text(self.h, id, value);
        }
        match view {
            View::Home => self.refresh_home(),
            View::Check => self.init_check(),
            View::Settings => self.init_settings(),
        }
        show(self.h, view);
        self.reposition();
        self.refresh_paint();
        if IsWindowVisible(self.h) != 0 {
            SetFocus(GetDlgItem(self.h, view.nav()));
        }
    }

    unsafe fn reposition(&mut self) {
        if self.view != View::Settings {
            ShowScrollBar(self.h, SB_VERT, false.into());
            self.scroll_offset = 0;
            self.scroll_max = 0;
            resize(self.h, self.view);
            return;
        }
        self.scroll_max = resize(self.h, self.view);
        ShowScrollBar(self.h, SB_VERT, (self.scroll_max > 0).into());
        self.scroll_to(self.scroll_offset);
    }

    unsafe fn scroll_to(&mut self, offset: i32) {
        self.scroll_offset = offset.clamp(0, self.scroll_max);
        if let Some(p) = &self.settings_positions {
            position_settings(self.h, p, self.scroll_offset);
        }
        if self.scroll_max > 0 {
            let info = SCROLLINFO {
                cbSize: size_of::<SCROLLINFO>() as u32,
                fMask: SIF_RANGE | SIF_PAGE | SIF_POS,
                nMin: 0,
                nMax: self.scroll_max,
                nPage: 1,
                nPos: self.scroll_offset,
                ..Default::default()
            };
            SetScrollInfo(self.h, SB_VERT, &info, 1);
        }
        InvalidateRect(self.h, null(), 1);
    }

    unsafe fn scroll_command(&mut self, w: WPARAM) {
        let mut info = SCROLLINFO {
            cbSize: size_of::<SCROLLINFO>() as u32,
            fMask: SIF_TRACKPOS,
            ..Default::default()
        };
        GetScrollInfo(self.h, SB_VERT, &mut info);
        let offset = match (w & 0xffff) as i32 {
            SB_LINEUP => self.scroll_offset - 28,
            SB_LINEDOWN => self.scroll_offset + 28,
            SB_PAGEUP => self.scroll_offset - 100,
            SB_PAGEDOWN => self.scroll_offset + 100,
            SB_TOP => 0,
            SB_BOTTOM => self.scroll_max,
            SB_THUMBTRACK | SB_THUMBPOSITION => info.nTrackPos,
            _ => return,
        };
        self.scroll_to(offset);
    }

    unsafe fn init_settings(&mut self) {
        self.draft_keys = self.cfg.bindings.scans;
        for (i, key) in self.draft_keys.iter().enumerate() {
            text(self.h, KEY1 + i as i32, &key_name(*key));
        }
        for (i, mode) in self.cfg.bindings.modes.iter().enumerate() {
            combo(
                self.h,
                MODE1 + i as i32,
                &[
                    self.mode(Mode::Off),
                    self.mode(Mode::Last),
                    self.mode(Mode::Neutral),
                ],
                *mode as usize,
            );
        }
        SendDlgItemMessageW(self.h, HOT, HKM_SETHOTKEY, usize::from(self.cfg.hotkey), 0);
        SendDlgItemMessageW(
            self.h,
            HOT,
            HKM_SETRULES,
            HKCOMB_NONE as usize,
            HOTKEYF_CONTROL as isize,
        );
        SendDlgItemMessageW(self.h, APPS, EM_SETLIMITTEXT, 12000, 0);
        text(self.h, APPS, &self.cfg.apps.join("\r\n"));
        check(self.h, STARTUP, startup_configured());
        check(self.h, STRICT_KEYBOARD, self.cfg.strict_keyboard);
        check(self.h, BEEP, self.cfg.beep);
        check(self.h, DIAG, self.cfg.diagnostics);
        combo(
            self.h,
            LANG,
            &["Русский", "English"],
            usize::from(self.cfg.english),
        );
        for (id, value) in [
            (SETTINGS_TITLE, self.tr("Настройки", "Settings")),
            (HOT_LABEL, self.tr("Горячая клавиша", "Toggle shortcut")),
            (
                APP_LABEL,
                self.tr(
                    "Приложения · пустой список — все окна",
                    "Applications · empty list means all windows",
                ),
            ),
            (ADD_APP, self.tr("Добавить EXE", "Add EXE")),
            (
                STRICT_KEYBOARD,
                self.tr("Требовать одну клавиатуру", "Require a single keyboard"),
            ),
            (STARTUP, self.tr("Автозапуск", "Start at sign-in")),
            (BEEP, self.tr("Звук", "Sound")),
            (
                DIAG,
                self.tr("Измерять время обработки", "Measure processing time"),
            ),
            (REFRESH, self.tr("Обновить данные", "Refresh data")),
            (SAVE, self.tr("Применить", "Apply")),
            (RESET_DRAFT, self.tr("Отменить правки", "Discard changes")),
            (SETTINGS_NOTICE, &self.notice),
        ] {
            text(self.h, id, value);
        }
        self.diagnostics();
    }

    unsafe fn diagnostics(&self) {
        let mut samples = if self.cfg.diagnostics {
            input::diagnostic_samples()
        } else {
            Vec::new()
        };
        let info = if !self.cfg.diagnostics {
            self.tr("Замеры выключены", "Measurement is off").to_owned()
        } else if samples.is_empty() {
            self.tr("Ожидаем события клавиатуры", "Waiting for keyboard events")
                .to_owned()
        } else {
            samples.sort_unstable();
            let n = samples.len();
            let us = samples[(n * 99).div_ceil(100) - 1] as f64 * 1e6 / frequency() as f64;
            format!("p99 {us:.2} µs · n={n}")
        };
        text(
            self.h,
            STATS,
            &format!(
                "{info}\r\n{} {}  ·  {} {}  ·  {} {}",
                self.tr("Сбросы", "Resets"),
                input::RESETS.load(Relaxed),
                self.tr("Установки хука", "Hook installs"),
                input::INSTALLS.load(Relaxed),
                self.tr("Сбои доставки", "Delivery errors"),
                input::DELIVERY_ERRORS.load(Relaxed)
            ),
        );
    }

    unsafe fn toggle(&mut self) {
        self.exercise.interrupt();
        self.cfg.enabled = !self.cfg.enabled;
        if self.cfg.enabled {
            if let Some(worker) = &mut self.worker {
                worker.restart_observer_if_needed();
            } else {
                self.worker = Worker::start(&self.cfg, self.h, false);
            }
        }
        self.publish();
        self.notice.clear();
        if self.storage_blocked || settings::save(&self.path, &self.cfg).is_err() {
            self.notice = self
                .tr("Параметры применены до выхода", "Applied until you exit")
                .to_owned();
        }
        if self.cfg.beep {
            MessageBeep(if self.cfg.enabled {
                MB_OK
            } else {
                MB_ICONEXCLAMATION
            });
        }
        self.redraw();
        if self.view == View::Settings {
            text(self.h, SETTINGS_NOTICE, &self.notice);
        }
    }

    unsafe fn apply(&mut self) {
        let mut proposed = self.cfg.clone();
        proposed.bindings.scans = self.draft_keys;
        for (i, slot) in proposed.bindings.modes.iter_mut().enumerate() {
            let Some(mode) =
                selected(self.h, MODE1 + i as i32).and_then(|x| Mode::from_value(x as u16))
            else {
                return;
            };
            *slot = mode;
        }
        proposed.hotkey = shortcut(self.h);
        proposed.apps = field(self.h, APPS)
            .lines()
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned)
            .collect();
        proposed.english = selected(self.h, LANG) == Some(1);
        proposed.strict_keyboard = checked(self.h, STRICT_KEYBOARD);
        proposed.beep = checked(self.h, BEEP);
        proposed.diagnostics = checked(self.h, DIAG);
        if !proposed.valid() {
            text(
                self.h,
                SETTINGS_NOTICE,
                self.tr(
                    "Проверьте разные клавиши, сочетание с модификатором и полные пути",
                    "Use distinct keys, a shortcut with a modifier and full paths",
                ),
            );
            return;
        }
        let rebind = !self.hot_registered || proposed.hotkey != self.cfg.hotkey;
        let new_id = 3 - self.hotkey_id;
        if rebind && !bind(self.h, new_id, proposed.hotkey) {
            text(
                self.h,
                SETTINGS_NOTICE,
                self.tr(
                    "Эта горячая клавиша недоступна",
                    "That shortcut is unavailable",
                ),
            );
            return;
        }
        if self.storage_blocked || settings::save(&self.path, &proposed).is_err() {
            if rebind {
                UnregisterHotKey(self.h, new_id);
            }
            text(
                self.h,
                SETTINGS_NOTICE,
                self.tr(
                    "Не удалось записать файл настроек",
                    "Could not write the settings file",
                ),
            );
            return;
        }
        if rebind {
            if self.hot_registered {
                UnregisterHotKey(self.h, self.hotkey_id);
            }
            self.hotkey_id = new_id;
            self.hot_registered = true;
        }
        self.cfg = proposed;
        let startup = checked(self.h, STARTUP);
        self.notice = if !set_startup(startup, &self.exe) {
            self.tr(
                "Настройки сохранены. Автозапуск изменить не удалось",
                "Settings saved. Could not update startup",
            )
            .to_owned()
        } else {
            self.tr("Настройки сохранены", "Settings saved").to_owned()
        };
        self.show_view(View::Settings);
        if self.tray {
            self.tray(NIM_MODIFY);
        }
    }

    unsafe fn choice(&self) -> (u8, u8, Mode) {
        let choice = selected(self.h, CHECK_CHOICES).unwrap_or(0).min(3);
        let group = choice / 2;
        let offset = group * 2;
        let scans = self.cfg.bindings.scans;
        let (a, b) = (scans[offset], scans[offset + 1]);
        if choice.is_multiple_of(2) {
            (a, b, self.cfg.bindings.modes[group])
        } else {
            (b, a, self.cfg.bindings.modes[group])
        }
    }

    unsafe fn init_check(&mut self) {
        self.exercise = Exercise::default();
        let scans = self.cfg.bindings.scans.map(|s| key_name(s));
        let choices = [
            format!("{} → {}", scans[0], scans[1]),
            format!("{} → {}", scans[1], scans[0]),
            format!("{} → {}", scans[2], scans[3]),
            format!("{} → {}", scans[3], scans[2]),
        ];
        combo(
            self.h,
            CHECK_CHOICES,
            &choices.each_ref().map(String::as_str),
            0,
        );
        text(
            self.h,
            CHECK_TITLE,
            self.tr("Проверка Snap Tap", "Test Snap Tap"),
        );
        text(self.h, CHECK_EXPECT_LABEL, self.tr("Ожидается", "Expected"));
        text(
            self.h,
            CHECK_RECEIVED_LABEL,
            self.tr("Получено", "Received"),
        );
        self.refresh_check();
    }

    fn can_check(&self, mode: Mode) -> bool {
        self.status() == Status::Active
            || (mode == Mode::Off && matches!(self.status(), Status::PairsOff | Status::Off))
    }

    unsafe fn refresh_check(&self) {
        let (first, second, mode) = self.choice();
        let a = key_name(first);
        let b = key_name(second);
        let instructions = if self.cfg.english {
            format!("Hold {a}. Press and release {b}, then release {a}.")
        } else {
            format!("Удерживайте {a}. Нажмите и отпустите {b}, затем отпустите {a}.")
        };
        text(self.h, CHECK_INSTRUCTIONS, &instructions);
        let running = self.exercise.result == ResultState::Running;
        text(
            self.h,
            CHECK_START,
            if running {
                self.tr("Остановить", "Stop test")
            } else {
                self.tr("Начать проверку", "Start test")
            },
        );
        let mut message = match self.exercise.result {
            ResultState::Running => format!(
                "{} {} / {}",
                self.tr("Получено событий", "Events received"),
                self.exercise.received().len(),
                self.exercise.expected().len()
            ),
            ResultState::Passed => self
                .tr(
                    "Проверка пройдена. Windows доставила ожидаемую последовательность.",
                    "Passed. Windows delivered the expected sequence.",
                )
                .to_owned(),
            ResultState::Mismatch => self
                .tr(
                    "Последовательность отличается. Отпустите клавиши и повторите шаги.",
                    "The sequence differs. Release the keys and repeat the steps.",
                )
                .to_owned(),
            ResultState::Interrupted => self
                .tr(
                    "Проверка прервана. Отпустите клавиши и начните заново.",
                    "Test interrupted. Release the keys and start again.",
                )
                .to_owned(),
            ResultState::Idle if !self.can_check(mode) => self.status_text().1,
            ResultState::Idle if mode == Mode::Off => self
                .tr(
                    "Для этой пары выключена обработка",
                    "Processing is off for this pair",
                )
                .to_owned(),
            ResultState::Idle => self
                .tr(
                    "Окно покажет фактически полученные нажатия и отпускания.",
                    "This window shows the key presses and releases it actually receives.",
                )
                .to_owned(),
        };
        if !self.exercise_note.is_empty() {
            message.clone_from(&self.exercise_note);
        }
        text(self.h, CHECK_RESULT, &message);
        EnableWindow(GetDlgItem(self.h, CHECK_CHOICES), (!running).into());
        EnableWindow(
            GetDlgItem(self.h, CHECK_START),
            (running || self.can_check(mode)).into(),
        );
        let sequence = |events: &[Received]| {
            if events.is_empty() {
                return "–".to_owned();
            }
            events
                .iter()
                .map(|event| {
                    format!(
                        "{}{}",
                        key_name(event.edge.scan),
                        if event.edge.up { "↑" } else { "↓" }
                    )
                })
                .collect::<Vec<_>>()
                .join("  ")
        };
        text(self.h, CHECK_EXPECT, &sequence(self.exercise.expected()));
        text(self.h, CHECK_RECEIVED, &sequence(self.exercise.received()));
    }

    unsafe fn begin_check(&mut self) {
        self.exercise_note.clear();
        if self.exercise.result == ResultState::Running {
            self.exercise.interrupt();
        } else {
            let (a, b, mode) = self.choice();
            if !self.can_check(mode) {
                return;
            }
            if input::current_down(self.cfg.bindings, self.h) != 0 {
                self.exercise_note = self
                    .tr(
                        "Сначала отпустите клавиши обеих пар",
                        "First release the keys in both pairs",
                    )
                    .to_owned();
            } else {
                self.exercise.start(a, b, mode);
            }
        }
        self.refresh_check();
        self.refresh_paint();
    }

    unsafe fn tray(&mut self, operation: u32) {
        let (status, reason) = self.status_text();
        let mut icon = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.h,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
            uCallbackMessage: TRAY,
            hIcon: LoadIconW(
                module(),
                if self.status() == Status::Active {
                    101usize as *const u16
                } else {
                    102usize as *const u16
                },
            ),
            ..Default::default()
        };
        let tip = format!("SOCD Desk · {status}\n{reason}");
        for (slot, unit) in icon.szTip.iter_mut().take(127).zip(tip.encode_utf16()) {
            *slot = unit;
        }
        let ok = Shell_NotifyIconW(operation, &icon) != 0;
        if operation == NIM_ADD {
            self.tray = ok;
            if ok {
                icon.Anonymous.uVersion = NOTIFYICON_VERSION_4;
                self.tray_v4 = Shell_NotifyIconW(NIM_SETVERSION, &icon) != 0;
            } else {
                ShowWindow(self.h, SW_SHOW);
            }
        }
    }

    unsafe fn visible(&mut self, view: Option<View>) {
        if let Some(view) = view {
            self.show_view(view);
        }
        ShowWindow(self.h, SW_RESTORE);
        SetForegroundWindow(self.h);
        SetFocus(GetDlgItem(self.h, self.view.nav()));
    }

    unsafe fn hide(&mut self) {
        self.exercise.interrupt();
        if self.tray {
            self.show_view(View::Home);
            ShowWindow(self.h, SW_HIDE);
        } else {
            self.exit();
        }
    }

    unsafe fn exit(&mut self) {
        if self.stopping {
            return;
        }
        self.stopping = true;
        let clean = self.worker.take().is_none_or(|mut worker| worker.stop());
        self.tray(NIM_DELETE);
        if self.hot_registered {
            UnregisterHotKey(self.h, self.hotkey_id);
        }
        PostQuitMessage(i32::from(!clean));
    }
}

thread_local! {static UI:RefCell<Option<Ui>>=const{RefCell::new(None)};}
fn with_ui<T>(f: impl FnOnce(&mut Ui) -> T) -> Option<T> {
    UI.with(|ui| ui.try_borrow_mut().ok()?.as_mut().map(f))
}

unsafe fn menu(h: HWND, w: WPARAM) {
    let Some((enabled, english, v4)) = with_ui(|ui| (ui.cfg.enabled, ui.cfg.english, ui.tray_v4))
    else {
        return;
    };
    let label = |r, e| if english { e } else { r };
    let mut pos = POINT::default();
    if v4 && w != 0 {
        pos.x = (w as u16 as i16) as i32;
        pos.y = ((w >> 16) as u16 as i16) as i32;
    } else {
        GetCursorPos(&mut pos);
    }
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return;
    }
    let toggle = if enabled {
        label("Выключить", "Turn off")
    } else {
        label("Включить", "Turn on")
    };
    for (id, value) in [
        (1, toggle),
        (2, label("Проверка", "Test")),
        (3, label("Настройки", "Settings")),
        (4, label("Выход", "Exit")),
    ] {
        AppendMenuW(menu, MF_STRING, id, wide(value).as_ptr());
    }
    SetForegroundWindow(h);
    let id = TrackPopupMenu(
        menu,
        TPM_RETURNCMD | TPM_RIGHTBUTTON,
        pos.x,
        pos.y,
        0,
        h,
        null(),
    );
    DestroyMenu(menu);
    PostMessageW(h, WM_NULL, 0, 0);
    with_ui(|ui| match id {
        1 => ui.toggle(),
        2 => ui.visible(Some(View::Check)),
        3 => ui.visible(Some(View::Settings)),
        4 => ui.exit(),
        _ => {}
    });
}

unsafe extern "system" fn dialog(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> isize {
    if let Some(value) = paint::dispatch(h, msg, w, l) {
        return value;
    }
    // Modal system APIs run without a Ui borrow so their nested pump can paint.
    if msg == OPEN_PICKER {
        if let Some(path) = choose_app(h) {
            with_ui(|ui| {
                if ui.view != View::Settings {
                    return;
                }
                let mut value = field(h, APPS);
                if value.lines().any(|entry| entry.eq_ignore_ascii_case(&path)) {
                    return;
                }
                if !value.is_empty() && !value.ends_with('\n') {
                    value.push_str("\r\n");
                }
                value.push_str(&path);
                if value.encode_utf16().count() <= 12000 {
                    text(h, APPS, &value);
                }
            });
        }
        return 1;
    }
    if msg == TRAY && matches!((l & 0xffff) as u32, WM_CONTEXTMENU | WM_RBUTTONUP) {
        menu(h, w);
        return 1;
    }
    with_ui(|ui| {
        if ui.taskbar_message != 0 && msg == ui.taskbar_message {
            ui.tray(NIM_ADD);
            return 1;
        }
        match msg {
            WM_INITDIALOG => {
                ui.h = h;
                return 0;
            }
            STATUS_EVENT => {
                if !ui.stopping {
                    if ui.exercise.result == ResultState::Running && !ui.can_check(ui.choice().2) {
                        ui.exercise.interrupt();
                    }
                    ui.redraw();
                    if ui.tray {
                        ui.tray(NIM_MODIFY);
                    }
                }
            }
            SHOW => ui.visible(None),
            WM_SETTINGCHANGE | WM_THEMECHANGED => paint::theme(h),
            WM_DPICHANGED => {
                PostMessageW(h, DPI_REFRESH, 0, 0);
                return 0;
            }
            DPI_REFRESH => {
                paint::fonts(h);
                ui.reposition();
                ui.refresh_paint();
            }
            WM_MEASUREITEM if l != 0 => {
                let item = &mut *(l as *mut MEASUREITEMSTRUCT);
                if item.CtlType != ODT_COMBOBOX {
                    return 0;
                }
                item.itemHeight =
                    22 * windows_sys::Win32::UI::HiDpi::GetDpiForWindow(h).max(96) / 96;
            }
            WM_VSCROLL if ui.view == View::Settings && l == 0 => ui.scroll_command(w),
            WM_HOTKEY if w == ui.hotkey_id as usize => ui.toggle(),
            WM_CLOSE => ui.hide(),
            WM_QUERYENDSESSION => return 1,
            WM_ENDSESSION if w != 0 => ui.exit(),
            WM_INPUTLANGCHANGE => {
                ui.redraw();
                return 0;
            }
            WM_ACTIVATE if w & 0xffff == WA_INACTIVE as usize => {
                if ui.exercise.result == ResultState::Running {
                    ui.exercise.interrupt();
                    ui.redraw();
                }
                if let Some(index) = ui.capture.take() {
                    text(h, KEY1 + index as i32, &key_name(ui.draft_keys[index]));
                }
            }
            TRAY => match (l & 0xffff) as u32 {
                NIN_SELECT | NIN_KEYSELECT | WM_LBUTTONUP => ui.visible(None),
                _ => return 0,
            },
            WM_COMMAND => {
                let id = (w & 0xffff) as i32;
                let notification = (w >> 16) as u32;
                match id {
                    NAV_HOME if ui.view != View::Home => ui.show_view(View::Home),
                    NAV_CHECK if ui.view != View::Check => ui.show_view(View::Check),
                    NAV_SETTINGS if ui.view != View::Settings => ui.show_view(View::Settings),
                    CHECK_START if ui.view == View::Check => ui.begin_check(),
                    CHECK_CHOICES if ui.view == View::Check && notification == CBN_SELCHANGE => {
                        ui.exercise = Exercise::default();
                        ui.exercise_note.clear();
                        ui.redraw();
                    }
                    SWITCH if ui.view == View::Home => ui.toggle(),
                    SAVE if ui.view == View::Settings => ui.apply(),
                    RESET_DRAFT if ui.view == View::Settings => {
                        ui.notice.clear();
                        ui.show_view(View::Settings);
                    }
                    REFRESH if ui.view == View::Settings => ui.diagnostics(),
                    ADD_APP if ui.view == View::Settings => {
                        PostMessageW(h, OPEN_PICKER, 0, 0);
                    }
                    IDCANCEL if ui.exercise.result == ResultState::Running => ui.begin_check(),
                    IDCANCEL if ui.view != View::Home => ui.show_view(View::Home),
                    IDCANCEL => ui.hide(),
                    KEY1..=KEY4 if ui.view == View::Settings && notification == BN_CLICKED => {
                        if let Some(previous) = ui.capture.replace((id - KEY1) as usize) {
                            text(
                                h,
                                KEY1 + previous as i32,
                                &key_name(ui.draft_keys[previous]),
                            );
                        }
                        text(h, id, ui.tr("Клавиша…", "Press a key…"));
                    }
                    _ => return 0,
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
        let mutex = Handle(CreateMutexW(null(), 0, wide(INSTANCE).as_ptr()));
        let exists = GetLastError() == ERROR_ALREADY_EXISTS;
        (!mutex.0.is_null()).then_some((mutex, exists))
    }
}

pub fn run(tray_only: bool) -> i32 {
    unsafe { start(tray_only) }
}

unsafe fn start(tray_only: bool) -> i32 {
    let Some((_instance, exists)) = instance() else {
        message(
            null_mut(),
            "Не удалось запустить SOCD Desk / Could not start SOCD Desk",
        );
        return 2;
    };
    let class_name = wide(MAIN_CLASS);
    if exists {
        for _ in 0..45 {
            let h = FindWindowW(class_name.as_ptr(), null());
            if !h.is_null() {
                let mut pid = 0;
                GetWindowThreadProcessId(h, &mut pid);
                AllowSetForegroundWindow(pid);
                PostMessageW(h, SHOW, 0, 0);
                return 0;
            }
            thread::sleep(Duration::from_millis(30));
        }
        message(
            null_mut(),
            "Уже запущен другой экземпляр SOCD Desk / SOCD Desk is already running",
        );
        return 2;
    }
    let path = app_data().map(|dir| {
        let _ = fs::create_dir_all(&dir);
        dir.join("settings.ini")
    });
    let store = path.as_deref().map(load).unwrap_or(Loaded::Blocked);
    let (cfg, notice, mut blocked) = match store {
        Loaded::Good(cfg) => (cfg, String::new(), false),
        Loaded::Recovered => (
            Config {
                enabled: false,
                ..Config::default()
            },
            "Сохранена копия повреждённых настроек".to_owned(),
            false,
        ),
        Loaded::Blocked => (
            Config {
                enabled: false,
                ..Config::default()
            },
            "Файл настроек недоступен".to_owned(),
            true,
        ),
    };
    if !notice.is_empty() && !blocked {
        blocked = path
            .as_deref()
            .is_none_or(|p| settings::save(p, &cfg).is_err());
    }
    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.into_os_string().into_string().ok())
        .unwrap_or_default();
    let controls = INITCOMMONCONTROLSEX {
        dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_STANDARD_CLASSES | ICC_HOTKEY_CLASS,
    };
    InitCommonControlsEx(&controls);
    let class = WNDCLASSW {
        lpfnWndProc: Some(DefDlgProcW),
        cbWndExtra: DLGWINDOWEXTRA as i32,
        hInstance: module(),
        lpszClassName: class_name.as_ptr(),
        hIcon: LoadIconW(module(), 101usize as *const u16),
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        ..Default::default()
    };
    if RegisterClassW(&class) == 0 {
        return 2;
    }
    UI.replace(Some(Ui {
        h: null_mut(),
        draft_keys: cfg.bindings.scans,
        cfg,
        worker: None,
        path: path.unwrap_or_default(),
        exe,
        view: View::Home,
        exercise: Exercise::default(),
        exercise_note: String::new(),
        storage_blocked: blocked,
        notice,
        capture: None,
        hotkey_id: 1,
        hot_registered: false,
        tray: false,
        tray_v4: false,
        taskbar_message: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
        stopping: false,
        settings_positions: None,
        scroll_max: 0,
        scroll_offset: 0,
    }));
    let h = CreateDialogParamW(module(), D_MAIN as *const u16, null_mut(), Some(dialog), 0);
    if h.is_null() {
        UI.replace(None);
        UnregisterClassW(class_name.as_ptr(), module());
        message(
            null_mut(),
            "Не удалось открыть окно / Could not open the window",
        );
        return 2;
    }
    paint::init(h);
    for id in [STARTUP, BEEP, DIAG, STRICT_KEYBOARD] {
        SetWindowSubclass(GetDlgItem(h, id), Some(paint::checkbox), 1, 0);
    }
    with_ui(|ui| {
        ui.settings_positions = Some(settings_positions(h));
        ui.hot_registered = bind(h, 1, ui.cfg.hotkey);
        let show_initial = !tray_only || !ui.notice.is_empty() || !ui.hot_registered;
        if !ui.hot_registered && ui.notice.is_empty() {
            ui.notice = ui
                .tr("Горячая клавиша недоступна", "The shortcut is unavailable")
                .to_owned();
        }
        ui.show_view(View::Home);
        if show_initial {
            ui.visible(None);
        }
        ui.worker = Worker::start(&ui.cfg, h, false);
        ui.redraw();
        ui.tray(NIM_ADD);
    });
    let mut msg = MSG::default();
    let result = loop {
        let rc = GetMessageW(&mut msg, null_mut(), 0, 0);
        if rc <= 0 {
            break if rc == 0 { msg.wParam as i32 } else { 2 };
        }
        let extra = GetMessageExtraInfo() as usize;
        let consumed = with_ui(|ui| ui.intercept(&msg, extra)).unwrap_or(false);
        if !consumed && IsDialogMessageW(h, &msg) == 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        } else if !consumed && msg.message == WM_KEYDOWN && msg.wParam == VK_TAB as usize {
            with_ui(|ui| {
                if ui.view == View::Settings && ui.scroll_max > 0 {
                    let control = GetFocus();
                    if let Some(delta) = scroll_for_focus(h, control) {
                        ui.scroll_to(ui.scroll_offset + delta);
                    }
                }
            });
        }
    };
    with_ui(|ui| ui.exit());
    DestroyWindow(h);
    UI.replace(None);
    paint::dispose();
    UnregisterClassW(class_name.as_ptr(), module());
    result
}

impl Ui {
    unsafe fn intercept(&mut self, msg: &MSG, extra: usize) -> bool {
        if msg.message == WM_MOUSEWHEEL && self.view == View::Settings && self.scroll_max > 0 {
            let mut cursor = POINT {
                x: (msg.lParam as u16 as i16) as i32,
                y: ((msg.lParam >> 16) as u16 as i16) as i32,
            };
            ScreenToClient(self.h, &mut cursor);
            let area = dialog_rect(self.h, 0, 40, 328, 324);
            if cursor.y >= area.top {
                let delta = ((msg.wParam >> 16) as u16 as i16) as i32;
                self.scroll_to(self.scroll_offset - delta.signum() * 44);
                return true;
            }
        }
        if !matches!(
            msg.message,
            WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP
        ) {
            return false;
        }
        if GetForegroundWindow() != self.h {
            return false;
        }
        let up = matches!(msg.message, WM_KEYUP | WM_SYSKEYUP);
        let scan = ((msg.lParam >> 16) & 0xff) as u8;
        let extended = msg.lParam & (1 << 24) != 0;
        let repeat = msg.lParam & (1 << 30) != 0;
        if self.view == View::Settings
            && self.scroll_max > 0
            && !up
            && matches!(msg.wParam as u16, VK_PRIOR | VK_NEXT)
        {
            self.scroll_to(
                self.scroll_offset
                    + if msg.wParam as u16 == VK_PRIOR {
                        -100
                    } else {
                        100
                    },
            );
            return true;
        }
        if let Some(index) = self.capture {
            if !up {
                if msg.wParam == VK_ESCAPE as usize {
                    self.capture = None;
                } else if !extended && permitted_scan(scan) {
                    self.draft_keys[index] = scan;
                    self.capture = None;
                }
                if self.capture.is_none() {
                    text(
                        self.h,
                        KEY1 + index as i32,
                        &key_name(self.draft_keys[index]),
                    );
                }
            }
            return true;
        }
        if self.exercise.result == ResultState::Running && !extended {
            let (a, b, _) = self.choice();
            if [a, b].contains(&scan) {
                // Native repeats on the currently delivered key are normal.
                let already_down = self
                    .exercise
                    .received()
                    .iter()
                    .rev()
                    .find(|r| r.edge.scan == scan)
                    .is_some_and(|r| !r.edge.up);
                if up || !repeat || !already_down || extra == input::OWN {
                    self.exercise.receive(Received {
                        edge: Edge::new(scan, up),
                        from_socd: extra == input::OWN,
                    });
                    self.redraw();
                }
                return true;
            }
        }
        false
    }
}
