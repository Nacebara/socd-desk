//! Coordinates are device-independent pixels in the designer's 760 × 580 frame.
use super::{canvas::*, input::Status};
use crate::{
    config::{Config, Scope},
    engine::Mode,
    probe::ResultState,
};
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum View {
    Home,
    Check,
    Settings,
    Welcome,
    About,
    Hotkey,
    TrayMenu,
}
impl View {
    pub fn indicator(self) -> Option<(f32, f32)> {
        let (_, x, width, _) = TABS.iter().find(|(_, _, _, view)| *view == self)?;
        Some((*x as f32 + 14., *width as f32 - 28.))
    }
}
pub const HOME: i32 = 10;
pub const TEST: i32 = 11;
pub const SETTINGS: i32 = 12;
pub const MIN: i32 = 13;
pub const CLOSE: i32 = 14;
pub const POWER: i32 = 20;
pub const AXIS: i32 = 30;
pub const ADD: i32 = 40;
pub const RUNNING: i32 = 41;
pub const REMOVE: i32 = 42;
pub const GLOBAL: i32 = 43;
pub const LIMITED: i32 = 44;
pub const APPLIST: i32 = 45;
pub const SHORTCUT: i32 = 50;
pub const AUTO: i32 = 51;
pub const SOUND: i32 = 52;
pub const STRICT_MODE: i32 = 53;
pub const DIAG: i32 = 54;
pub const RU: i32 = 55;
pub const EN: i32 = 56;
pub const APPLY: i32 = 60;
pub const CANCEL: i32 = 61;
pub const ABOUT: i32 = 62;
pub const LICENSE: i32 = 63;
pub const FOLDER: i32 = 64;
pub const RELEASES: i32 = 65;
pub const RELEASE_URL: Option<&str> = option_env!("SOCD_EFFECTIVE_RELEASE_URL");
pub const COPY: i32 = 66;
pub const ELEVATE: i32 = 67;
pub const BEGIN: i32 = 70;
pub const ORDER: i32 = 71;
pub const NEXT: i32 = 72;
pub const REMAP: i32 = 80;
const TABS: [(i32, i32, i32, View); 3] = [
    (HOME, 26, 92, View::Home),
    (TEST, 121, 102, View::Check),
    (SETTINGS, 226, 118, View::Settings),
];
#[derive(Clone)]
pub struct Display {
    pub view: View,
    pub cfg: Config,
    pub status: Status,
    pub elevation_available: bool,
    pub names: [String; 4],
    pub down: u8,
    pub output: u8,
    pub startup: bool,
    pub settings_dirty: bool,
    pub notice: String,
    pub order: usize,
    pub expected: Vec<String>,
    pub received: Vec<String>,
    pub result: ResultState,
    pub counters: [u64; 3],
    pub timing: String,
    pub page: u8,
    pub focus: i32,
    pub capture: Option<usize>,
    pub hot_label: String,
    pub selected_app: usize,
    pub nav_indicator: Option<(f32, f32)>,
    pub pointer: Option<(i32, bool)>,
}
#[derive(Clone)]
pub struct Hit {
    pub id: i32,
    pub r: Rect,
    pub name: String,
}
#[derive(Default)]
pub struct Scene {
    pub marks: Vec<Mark>,
    pub hits: Vec<Hit>,
}
type R = (i32, i32, i32, i32);
fn r((x, y, w, h): R) -> Rect {
    rect(x, y, w, h)
}
impl Scene {
    fn box_(&mut self, a: R, rad: f32, bg: u32, edge: u32) {
        self.marks
            .push(Mark::Box(r(a), rad, Fill::Solid(bg), edge, false))
    }
    fn accent(&mut self, a: R, rad: f32) {
        self.marks
            .push(Mark::Box(r(a), rad, Fill::Accent, 0, false))
    }
    fn card(&mut self, a: R) {
        self.box_(a, 14., PANEL, CARD_BORDER)
    }
    fn txt(&mut self, a: R, s: impl AsRef<str>, size: f32, c: u32, bold: bool, center: bool) {
        self.marks
            .push(Mark::Text(r(a), s.as_ref().into(), size, c, bold, center))
    }
    fn label(&mut self, a: R, s: impl AsRef<str>) {
        self.txt(a, s, 12., SECOND, true, false)
    }
    fn hit(&mut self, id: i32, a: R, s: impl Into<String>) {
        self.hits.push(Hit {
            id,
            r: r(a),
            name: s.into(),
        })
    }
    fn btn(&mut self, id: i32, a: R, s: &str, active: bool) {
        if active {
            self.accent(a, 9.);
        } else {
            self.box_(a, 9., RAISED, LINE);
        }
        self.txt(a, s, 14., if active { INK } else { TEXT }, active, true);
        self.hit(id, a, s)
    }
    fn toggle(&mut self, id: i32, x: i32, y: i32, on: bool, label: &str) {
        if on {
            self.accent((x, y, 44, 26), 13.);
        } else {
            self.box_((x, y, 44, 26), 13., SELECTED_TAB, LINE);
        }
        self.box_(
            (x + if on { 22 } else { 4 }, y + 4, 18, 18),
            9.,
            if on { INK } else { TEXT },
            0,
        );
        self.hit(
            id,
            (x - 3, y - 3, 50, 32),
            format!("{label} · {}", if on { "☑" } else { "☐" }),
        )
    }
    fn tokens(&mut self, x: i32, y: i32, labels: &[String], w: i32) {
        self.token_slots(x, y, labels, w, labels.len());
    }
    fn token_slots(&mut self, x: i32, y: i32, labels: &[String], w: i32, slots: usize) {
        let slots = slots.max(1) as i32;
        let each = ((w - 6 * (slots - 1)) / slots).clamp(28, 66);
        for (i, s) in labels.iter().enumerate() {
            let a = (x + (each + 6) * i as i32, y, each, 29);
            self.box_(a, 6., RAISED, LINE);
            self.txt(a, s, 14., TEXT, true, true)
        }
    }
}
impl Display {
    pub fn tray_labels(&self) -> [String; 4] {
        [
            self.tr("Открыть", "Open"),
            if self.cfg.enabled {
                self.tr("Выключить", "Turn off")
            } else {
                self.tr("Включить", "Turn on")
            },
            self.tr("Настройки", "Settings"),
            self.tr("Выход", "Exit"),
        ]
        .map(str::to_owned)
    }

    pub fn tr<'a>(&self, a: &'a str, b: &'a str) -> &'a str {
        if self.cfg.english {
            b
        } else {
            a
        }
    }
    pub fn app(&self) -> String {
        self.cfg
            .apps
            .get(self.selected_app)
            .or(self.cfg.apps.first())
            .and_then(|p| p.rsplit(['\\', '/']).next())
            .unwrap_or("—")
            .into()
    }
    pub fn status_line(&self) -> String {
        let t = |a, b| self.tr(a, b);
        match self.status {
            Status::Active => t("✓  Ввод подтверждён", "✓  Input confirmed"),
            Status::AwaitingInput => t("Ждём первое нажатие", "Waiting for first input"),
            Status::Starting => t("Подключаем обработчик", "Starting input handler"),
            Status::Off => t("Обычный ввод", "Standard input"),
            Status::PairsOff => t("Обе пары выключены", "Both pairs are off"),
            Status::Outside => {
                return if self.cfg.scope == Scope::Everywhere {
                    t("Ждёт активное окно", "Waiting for an active window").into()
                } else if self.cfg.apps.is_empty() {
                    t("Добавьте приложение", "Add an application").into()
                } else {
                    format!("{} {}", t("Ждёт окно:", "Waiting for:"), self.app())
                }
            }
            Status::Settings => t("В настройках ввод обычный", "Standard input in Settings"),
            Status::Privilege => t("Окно с повышенными правами", "Target has higher privileges"),
            Status::Desktop => t("Сеанс недоступен", "Desktop unavailable"),
            Status::NoKeyboard => t("Подключите клавиатуру", "Connect a keyboard"),
            Status::Multiple => t(
                "Включён режим одной клавиатуры",
                "Single-keyboard mode is on",
            ),
            Status::SharedKey => t(
                "Отпустите клавиши на обеих клавиатурах",
                "Release keys on both keyboards",
            ),
            Status::Monitoring => t(
                "Наблюдатель клавиатуры недоступен",
                "Keyboard observer unavailable",
            ),
            Status::Held => t("Отпустите клавиши пары", "Release the pair keys"),
            Status::Delivery => t(
                "Сбой доставки. Выключите и включите",
                "Delivery failed. Toggle off and on",
            ),
            Status::Hook => t("Обработчик недоступен", "Hook unavailable"),
            Status::Remote => t("Удалённый сеанс", "Remote session"),
        }
        .into()
    }
    pub fn scene(&self) -> Scene {
        let mut s = Scene::default();
        let t = |a, b| self.tr(a, b);
        s.box_((0, 0, 760, 40), 0., BG, 0);
        s.accent((17, 12, 18, 18), 6.);
        s.txt((43, 0, 104, 40), "SOCD Desk", 15., TEXT, true, false);
        s.txt(
            (148, 0, 104, 40),
            env!("CARGO_PKG_VERSION"),
            13.,
            SECOND,
            false,
            false,
        );
        s.txt((668, 0, 46, 40), "−", 17., SECOND, false, true);
        s.hit(MIN, (668, 0, 46, 40), t("Свернуть", "Minimize"));
        s.txt((714, 0, 46, 40), "×", 18., SECOND, false, true);
        s.hit(CLOSE, (714, 0, 46, 40), t("Закрыть", "Close"));
        s.box_((0, 39, 760, 1), 0., LINE, 0);
        s.box_((0, 0, 759, 579), 12., 0, FRAME_BORDER);
        if matches!(self.view, View::Home | View::Check | View::Settings) {
            s.box_((21, 53, 328, 43), 11., PANEL, LINE);
            for ((id, x, w, v), label) in TABS.into_iter().zip([
                t("Главная", "Home"),
                t("Проверка", "Test"),
                t("Настройки", "Settings"),
            ]) {
                let a = (x, 58, w, 33);
                s.box_(a, 8., if self.view == v { SELECTED_TAB } else { 0 }, 0);
                s.txt(
                    a,
                    label,
                    15.,
                    if self.view == v { TEXT } else { SECOND },
                    self.view == v,
                    true,
                );
                s.hit(id, a, label)
            }
            if let Some((x, w)) = self.nav_indicator.or_else(|| self.view.indicator()) {
                s.marks.push(Mark::Box(
                    Rect {
                        x,
                        y: 87.,
                        w,
                        h: 2.,
                    },
                    1.,
                    Fill::Solid(ORANGE),
                    0,
                    false,
                ));
            }
        }
        match self.view {
            View::Home => self.home(&mut s),
            View::Settings => self.settings(&mut s),
            View::Check => self.check(&mut s),
            View::TrayMenu => {
                s.card((436, 316, 274, 180));
                for (i, label) in self.tray_labels().iter().enumerate() {
                    let y = 325 + i as i32 * 40;
                    if i == 0 {
                        s.box_((447, y, 252, 36), 8., SELECTED_TAB, LINE);
                    }
                    s.txt((462, y, 219, 36), label, 15., TEXT, false, false);
                }
                s.accent((664, 525, 26, 26), 8.);
                s.txt((664, 525, 26, 26), "✓", 14., INK, true, true);
            }
            _ => self.overlay(&mut s),
        }
        if !self.notice.is_empty() && self.view != View::Home {
            let area = if self.view == View::Settings {
                (39, 456, 314, 54)
            } else {
                (22, 548, 413, 27)
            };
            s.txt(area, &self.notice, 12., TEXT, false, false)
        }
        if let Some((id, pressed)) = self.pointer {
            if let Some(hit) = s.hits.iter().find(|h| h.id == id) {
                let area = Rect {
                    x: hit.r.x + 1.,
                    y: hit.r.y + 1.,
                    w: hit.r.w - 2.,
                    h: hit.r.h - 2.,
                };
                let stroke = if pressed { 0xccf78b35 } else { 0x66ffffff };
                let radius = if id == POWER { 45. } else { 8. };
                s.marks
                    .push(Mark::Box(area, radius, Fill::Solid(0), stroke, false));
            }
        }
        if let Some(h) = s.hits.iter().find(|h| h.id == self.focus) {
            let mut a = h.r;
            a.x += 2.;
            a.y += 2.;
            a.w -= 4.;
            a.h -= 4.;
            // The dark inner stroke keeps keyboard focus visible on an orange fill.
            let inner = Rect {
                x: a.x + 2.,
                y: a.y + 2.,
                w: a.w - 4.,
                h: a.h - 4.,
            };
            s.marks
                .push(Mark::Box(inner, 6., Fill::Solid(0), BG, false));
            s.marks
                .push(Mark::Box(a, 8., Fill::Solid(0), ORANGE, false));
        }
        s
    }
    fn home(&self, s: &mut Scene) {
        let t = |a, b| self.tr(a, b);
        s.card((21, 113, 270, 309));
        s.card((305, 113, 434, 309));
        let state = match self.status {
            Status::Active | Status::AwaitingInput => t("Работает", "Running"),
            Status::Starting => t("Запуск", "Starting"),
            Status::Off | Status::PairsOff => t("Выключено", "Off"),
            _ => t("Пауза", "Paused"),
        };
        let elevation = self.status == Status::Privilege || self.elevation_available;
        let scope_pause = elevation || self.status == Status::Outside;
        if !scope_pause {
            s.box_((40, 132, 126, 29), 15., RAISED, LINE);
            s.txt((65, 132, 95, 29), state, 14., TEXT, false, false);
            let confirmed = self.status == Status::Active;
            s.box_(
                (51, 142, 9, 9),
                4.5,
                if confirmed { ORANGE } else { 0 },
                if confirmed { 0 } else { SECOND },
            );
        }
        let on = self.cfg.enabled;
        if on {
            for (grow, tint) in [(21, 0x06), (14, 0x0b), (8, 0x23)] {
                s.box_(
                    (110 - grow, 185 - grow, 92 + 2 * grow, 92 + 2 * grow),
                    (46 + grow) as f32,
                    (tint << 24) | (ORANGE & 0x00ffffff),
                    0,
                );
            }
            s.accent((110, 185, 92, 92), 46.);
        } else {
            s.box_((110, 185, 92, 92), 46., RAISED, LINE);
        }
        s.marks.push(Mark::Power(
            rect(143, 216, 26, 29),
            if on { INK } else { TEXT },
        ));
        s.hit(
            POWER,
            (110, 185, 92, 92),
            if on {
                t("Выключить Snap Tap", "Turn off Snap Tap")
            } else {
                t("Включить Snap Tap", "Turn on Snap Tap")
            },
        );
        s.txt(
            (31, 283, 250, 35),
            if on {
                t("Включено", "Enabled")
            } else {
                t("Выключено", "Disabled")
            },
            22.,
            TEXT,
            true,
            true,
        );
        s.txt(
            (36, 320, 240, 52),
            format!(
                "{}\n{} {}",
                if on {
                    t("Нажмите, чтобы выключить", "Press to turn off")
                } else {
                    t("Нажмите, чтобы включить", "Press to turn on")
                },
                t("или", "or"),
                self.hot_label
            ),
            14.,
            SECOND,
            false,
            true,
        );
        if !scope_pause {
            s.txt(
                (39, 376, 239, 38),
                self.status_line(),
                13.,
                SECOND,
                false,
                false,
            );
        }
        s.label((324, 128, 389, 25), t("ЧТО ПОЛУЧАЕТ ИГРА", "GAME INPUT"));
        for (i, x, y) in [
            (2usize, 389, 162),
            (0, 325, 226),
            (3, 389, 226),
            (1, 453, 226),
        ] {
            let bit = 1 << i;
            let active = self.output & bit != 0;
            let suppressed = self.down & bit != 0 && !active;
            let a = (x, y, 56, 56);
            s.box_((x, y + 3, 56, 56), 12., 0xff090a0d, 0);
            s.box_(
                (x - 3, y - 3, 62, 62),
                14.,
                if active { 0x24f78b35 } else { 0 },
                0,
            );
            s.marks.push(Mark::Box(
                r(a),
                12.,
                if active {
                    Fill::Accent
                } else {
                    Fill::Solid(RAISED)
                },
                LINE,
                suppressed,
            ));
            s.txt(
                a,
                &self.names[i],
                19.,
                if active {
                    INK
                } else if suppressed {
                    SECOND
                } else {
                    TEXT
                },
                true,
                true,
            );
            s.marks.push(Mark::Stroke(
                rect(x + 19, y + 28, 18, 0),
                if suppressed { SECOND } else { 0 },
            ));
            s.hit(
                REMAP + i as i32,
                a,
                format!("{} {}", t("Переназначить", "Rebind"), self.names[i]),
            );
        }
        let labels = |mask: u8| {
            let v = (0..4)
                .filter(|i| mask & (1 << i) != 0)
                .map(|i| self.names[i].as_str())
                .collect::<Vec<_>>();
            if v.is_empty() {
                "—".to_owned()
            } else {
                v.join(" + ")
            }
        };
        s.txt(
            (531, 166, 193, 23),
            t("Вы держите", "You hold"),
            14.,
            SECOND,
            false,
            false,
        );
        s.txt(
            (531, 190, 185, 27),
            labels(self.down),
            18.,
            TEXT,
            true,
            false,
        );
        s.txt(
            (531, 221, 193, 24),
            t("Игра получает", "Game input"),
            14.,
            SECOND,
            false,
            false,
        );
        s.txt(
            (531, 245, 187, 39),
            labels(self.output),
            28.,
            END,
            true,
            false,
        );
        for g in 0..2 {
            let y = 300 + g as i32 * 46;
            s.txt(
                (324, y, 100, 35),
                format!("{} ⇄ {}", self.names[g * 2], self.names[g * 2 + 1]),
                15.,
                TEXT,
                true,
                false,
            );
            s.box_((421, y, 300, 35), 9., BG, LINE);
            for (k, x, w, label) in [
                (0, 424, 53, t("Выкл", "Off")),
                (1, 477, 147, t("Последняя нажатая", "Last pressed")),
                (2, 624, 94, t("Нейтраль", "Neutral")),
            ] {
                let a = (x, y + 3, w, 29);
                let sel = k == self.cfg.bindings.modes[g] as i32;
                if sel {
                    s.box_(a, 6., 0xff2a2e38, 0)
                }
                s.txt(a, label, 13., if sel { TEXT } else { SECOND }, false, true);
                s.hit(
                    AXIS + g as i32 * 3 + k,
                    a,
                    format!(
                        "{} ⇄ {} · {label}",
                        self.names[g * 2],
                        self.names[g * 2 + 1]
                    ),
                );
            }
        }
        for (x, w) in [(21, 230), (265, 230), (509, 230)] {
            s.card((x, 437, w, 99))
        }
        s.label((39, 450, 191, 24), t("РАБОТАЕТ В", "APPLICATIONS"));
        let scoped = match self.cfg.scope {
            Scope::Everywhere => t("Везде", "Everywhere").to_owned(),
            Scope::Selected if self.cfg.apps.is_empty() => t("Список пуст", "No apps").into(),
            Scope::Selected => self.app(),
        };
        if scope_pause {
            s.box_((162, 450, 72, 24), 12., RAISED, LINE);
            s.txt(
                (162, 450, 72, 24),
                t("Пауза", "Paused"),
                12.,
                TEXT,
                false,
                true,
            );
        }
        if elevation {
            s.txt(
                (39, 473, 195, 28),
                t("Окно с повышенными правами", "Target window runs elevated"),
                11.,
                SECOND,
                false,
                false,
            );
            let a = (35, 502, 202, 30);
            let label = t(
                "Перезапустить от администратора",
                "Restart as administrator",
            );
            s.box_(a, 8., RAISED, LINE);
            s.txt(a, label, 10., TEXT, true, true);
            s.hit(ELEVATE, a, label);
        } else {
            s.btn(APPLIST, (39, 478, 95, 28), &scoped, false);
            s.btn(ADD, (138, 478, 100, 28), t("+ Добавить", "+ Add"), false);
            if scope_pause {
                s.txt(
                    (39, 508, 196, 24),
                    self.status_line(),
                    12.,
                    SECOND,
                    false,
                    false,
                );
            }
        }
        s.label((282, 450, 195, 24), t("ГОРЯЧАЯ КЛАВИША", "SHORTCUT"));
        s.tokens(
            283,
            478,
            &self
                .hot_label
                .split(" + ")
                .map(String::from)
                .collect::<Vec<_>>(),
            190,
        );
        s.hit(
            SHORTCUT,
            (282, 476, 192, 33),
            t("Изменить горячую клавишу", "Change shortcut"),
        );
        s.label((526, 450, 170, 24), t("АВТОЗАПУСК", "START AT SIGN-IN"));
        s.txt(
            (526, 476, 132, 40),
            t("При входе в Windows", "When Windows starts"),
            14.,
            TEXT,
            false,
            false,
        );
        s.toggle(
            AUTO,
            677,
            475,
            self.startup,
            t("Автозапуск", "Start at sign-in"),
        );
        s.txt((22, 542, 715, 29), &self.notice, 13., SECOND, false, false);
    }
    fn check(&self, s: &mut Scene) {
        let t = |a, b| self.tr(a, b);
        let first = (self.order / 2) * 2 + self.order % 2;
        let second = first ^ 1;
        let a = &self.names[first];
        let b = &self.names[second];
        let done = self.result == ResultState::Passed;
        s.card((21, 113, 291, 434));
        s.card((326, 113, 413, 186));
        s.card((326, 313, 413, 107));
        s.label((39, 127, 254, 24), t("ПРОВЕРКА ЗА 10 СЕКУНД", "KEY TEST"));
        let steps = if self.cfg.english {
            vec![
                format!("Hold {a}"),
                format!("Press {b} while holding {a}"),
                format!("Release {b}"),
                format!("Release {a}"),
            ]
        } else {
            vec![
                format!("Зажмите {a}"),
                format!("Нажмите {b}, не отпуская {a}"),
                format!("Отпустите {b}"),
                format!("Отпустите {a}"),
            ]
        };
        let thresholds = if self.cfg.bindings.modes[first / 2] == Mode::Last {
            [1, 3, 5, 6]
        } else {
            [1, 2, 3, 4]
        };
        for (i, label) in steps.iter().enumerate() {
            let y = 166 + i as i32 * 44;
            let ok = (done || self.result == ResultState::Running)
                && self.received.len() >= thresholds[i];
            s.box_((40, y, 28, 28), 14., if ok { ORANGE } else { RAISED }, LINE);
            s.txt(
                (40, y, 28, 28),
                if ok {
                    "✓".into()
                } else {
                    (i + 1).to_string()
                },
                14.,
                if ok { INK } else { TEXT },
                true,
                true,
            );
            s.txt((78, y - 2, 219, 32), label, 15., TEXT, false, false)
        }
        s.txt(
            (39, 343, 248, 78),
            t(
                "Окно показывает нажатия и отпускания, которые Windows доставила программе.",
                "This window shows the key presses and releases delivered by Windows.",
            ),
            14.,
            SECOND,
            false,
            false,
        );
        s.btn(
            ORDER,
            (40, 468, 237, 33),
            &format!("{}: {a} → {b}  ▾", t("Пара", "Pair")),
            false,
        );
        s.label((344, 127, 373, 24), t("ПОСЛЕДОВАТЕЛЬНОСТЬ", "SEQUENCE"));
        for (y, label, v) in [
            (159, t("Ожидалось", "Expected"), &self.expected),
            (225, t("Получено", "Received"), &self.received),
        ] {
            s.txt((344, y, 365, 23), label, 14., SECOND, false, false);
            s.token_slots(344, y + 25, v, 316, self.expected.len().max(v.len()));
        }
        let banner = match self.result {
            ResultState::Passed => t("Проверка пройдена", "Test passed"),
            ResultState::Running => t("Проверка идёт", "Listening"),
            ResultState::Mismatch => t("Порядок отличается", "Sequence mismatch"),
            ResultState::Interrupted => t("Проверка прервана", "Test interrupted"),
            _ => t("Готово к проверке", "Ready to test"),
        };
        let banner_x = if done {
            s.box_((345, 349, 36, 36), 18., ORANGE, 0);
            s.txt((345, 349, 36, 36), "✓", 16., INK, true, true);
            389
        } else {
            344
        };
        s.txt(
            (banner_x, 326, 595 - banner_x, 31),
            banner,
            15.,
            TEXT,
            true,
            false,
        );
        s.txt(
            (banner_x, 356, 586 - banner_x, 57),
            if done {
                t(
                    "Windows доставила ожидаемую последовательность.",
                    "Windows delivered the expected sequence.",
                )
            } else {
                t("Выполните шаги слева.", "Follow the steps on the left.")
            },
            13.,
            SECOND,
            false,
            false,
        );
        s.btn(
            BEGIN,
            (597, 348, 124, 39),
            if done {
                t("Повторить", "Repeat")
            } else if self.result == ResultState::Running {
                t("Остановить", "Stop")
            } else {
                t("Начать", "Start")
            },
            false,
        );
        for (i, (label, n)) in [
            (t("События", "Events"), self.received.len() as u64),
            (t("Сбои", "Errors"), self.counters[2]),
            (t("Сбросы", "Resets"), self.counters[0]),
        ]
        .iter()
        .enumerate()
        {
            let x = 326 + i as i32 * 143;
            s.card((x, 435, 127, 98));
            s.txt((x + 13, 446, 104, 35), label, 13., SECOND, false, false);
            s.txt(
                (x + 13, 483, 102, 39),
                n.to_string(),
                26.,
                TEXT,
                true,
                false,
            );
        }
    }
    fn settings(&self, s: &mut Scene) {
        let t = |a, b| self.tr(a, b);
        s.card((21, 113, 352, 215));
        s.card((21, 342, 352, 105));
        s.card((388, 113, 351, 247));
        s.card((388, 374, 351, 131));
        s.label(
            (39, 127, 305, 23),
            t("ОБЛАСТЬ ДЕЙСТВИЯ", "APPLICATION SCOPE"),
        );
        for (id, y, selected, label) in [
            (
                GLOBAL,
                155,
                self.cfg.scope == Scope::Everywhere,
                t("Везде", "Everywhere"),
            ),
            (
                LIMITED,
                185,
                self.cfg.scope == Scope::Selected,
                t("Только выбранные приложения", "Selected applications only"),
            ),
        ] {
            s.box_(
                (45, y + 6, 15, 15),
                8.,
                BG,
                if selected { ORANGE } else { SECOND },
            );
            if selected {
                s.box_((49, y + 10, 7, 7), 4., ORANGE, 0)
            }
            s.txt((72, y, 273, 28), label, 15., TEXT, false, false);
            s.hit(
                id,
                (40, y, 310, 28),
                format!("{} {label}", if selected { "◉" } else { "○" }),
            );
        }
        s.box_((40, 222, 313, 36), 9., RAISED, 0);
        s.txt(
            (51, 222, 258, 36),
            if self.cfg.apps.is_empty() {
                t("Список пуст", "No applications").into()
            } else {
                format!("{}  ▾", self.app())
            },
            14.,
            TEXT,
            false,
            false,
        );
        let app_list_label = t("Список приложений", "Application list");
        s.hit(
            APPLIST,
            (40, 222, 265, 36),
            if self.cfg.apps.is_empty() {
                app_list_label.to_owned()
            } else {
                format!("{app_list_label} · {}", self.app())
            },
        );
        if !self.cfg.apps.is_empty() {
            s.txt((311, 222, 39, 36), "×", 18., SECOND, false, true);
            s.hit(
                REMOVE,
                (311, 222, 39, 36),
                t("Удалить выбранное", "Remove selected app"),
            )
        }
        s.btn(
            ADD,
            (40, 271, 151, 38),
            t("+ Добавить EXE", "+ Add EXE"),
            false,
        );
        s.btn(
            RUNNING,
            (200, 271, 153, 38),
            t("Из запущенных", "Running apps"),
            false,
        );
        s.label((39, 354, 300, 25), t("ГОРЯЧАЯ КЛАВИША", "SHORTCUT"));
        s.tokens(
            40,
            393,
            &self
                .hot_label
                .split(" + ")
                .map(String::from)
                .collect::<Vec<_>>(),
            165,
        );
        s.btn(
            SHORTCUT,
            (234, 389, 119, 38),
            t("Изменить", "Change"),
            false,
        );
        s.label((406, 127, 310, 23), t("СИСТЕМА", "SYSTEM"));
        for (id, y, on, label, sub) in [
            (
                AUTO,
                158,
                self.startup,
                t("Автозапуск", "Start at sign-in"),
                t("При входе в Windows", "When Windows starts"),
            ),
            (
                SOUND,
                207,
                self.cfg.beep,
                t("Звук", "Sound"),
                t("Сигнал переключения", "Play a toggle sound"),
            ),
            (
                STRICT_MODE,
                305,
                self.cfg.strict_keyboard,
                t("Одна клавиатура", "Single keyboard"),
                t(
                    "Пауза при нескольких источниках",
                    "Pause for multiple keyboards",
                ),
            ),
        ] {
            s.txt((406, y, 246, 21), label, 15., TEXT, false, false);
            s.txt((406, y + 20, 253, 20), sub, 12., SECOND, false, false);
            s.toggle(id, 677, y + 7, on, label)
        }
        s.txt(
            (406, 257, 100, 30),
            t("Язык", "Language"),
            15.,
            TEXT,
            false,
            false,
        );
        s.box_((562, 254, 161, 35), 9., BG, LINE);
        for (id, x, w, selected, label) in [
            (RU, 566, 82, !self.cfg.english, "Русский"),
            (EN, 649, 70, self.cfg.english, "English"),
        ] {
            let area = (x, 257, w, 29);
            if selected {
                s.box_(area, 7., SELECTED_TAB, 0);
            }
            s.txt(
                area,
                label,
                14.,
                if selected { TEXT } else { SECOND },
                selected,
                true,
            );
            s.hit(id, area, label);
        }
        s.label((406, 383, 317, 22), t("ДИАГНОСТИКА", "DIAGNOSTICS"));
        for (i, (label, n)) in [
            (t("Сбросы", "Resets"), self.counters[0].to_string()),
            (t("Установки", "Installs"), self.counters[1].to_string()),
            (t("Сбои", "Errors"), self.counters[2].to_string()),
            ("p99", self.timing.clone()),
        ]
        .iter()
        .enumerate()
        {
            let x = 406 + i as i32 * 77;
            s.txt((x, 407, 78, 26), n, 17., TEXT, true, false);
            s.txt((x, 431, 78, 19), label, 12., SECOND, false, false)
        }
        s.txt(
            (406, 460, 250, 33),
            t("Измерять время обработки", "Measure processing time"),
            14.,
            TEXT,
            false,
            false,
        );
        s.toggle(
            DIAG,
            677,
            465,
            self.cfg.diagnostics,
            t("Диагностика", "Diagnostics"),
        );
        s.box_((0, 517, 760, 1), 0., LINE, 0);
        for (id, x, w, label) in [
            (ABOUT, 19, 106, t("О программе", "About")),
            (LICENSE, 127, 82, t("Лицензия", "License")),
            (FOLDER, 211, 135, t("Папка настроек", "Settings folder")),
        ] {
            s.txt((x, 521, w, 28), label, 13., SECOND, false, false);
            s.hit(id, (x, 521, w, 28), label)
        }
        s.btn(
            CANCEL,
            (437, 528, 166, 40),
            t("Отменить правки", "Discard changes"),
            false,
        );
        s.btn(
            APPLY,
            (611, 528, 128, 40),
            t("Применить", "Apply"),
            self.settings_dirty,
        );
    }
    fn overlay(&self, s: &mut Scene) {
        let t = |a, b| self.tr(a, b);
        s.card((52, 92, 656, 389));
        let (title, body) = match self.view {
            View::Welcome => match self.page {
                0 => (
                    t("Добро пожаловать", "Welcome"),
                    t(
                        "SOCD Desk управляет парами A/D и W/S. Если зажать обе клавиши, побеждает последняя. При её отпускании возвращается удерживаемая.",
                        "SOCD Desk manages A/D and W/S. Hold both keys and the last press wins. Release it and the held key resumes.",
                    ),
                ),
                1 => (
                    t("Где включить обработку?", "Choose the application scope"),
                    t(
                        "Выберите приложение или явно включите обработку везде. Можно продолжить с пустым списком и добавить приложение позже.",
                        "Choose an application or explicitly enable processing everywhere. You can continue with an empty list and add an application later.",
                    ),
                ),
                _ => (
                    t("Перед началом игры", "Before playing"),
                    t(
                        "Программа использует хук клавиатуры и SendInput. Античиты и антивирусы могут реагировать на них. В некоторых играх Snap Tap запрещён. Проверьте правила сервера. Риск использования принимаете вы.",
                        "This app uses a keyboard hook and SendInput. Anti-cheat and antivirus software may flag them. Some games forbid Snap Tap. Check server rules. You accept responsibility for use.",
                    ),
                ),
            },
            View::Hotkey if self.capture.is_some() => (
                t("Переназначение", "Rebind key"),
                t(
                    "Нажмите новую физическую клавишу. Esc — отмена.",
                    "Press a new physical key. Escape cancels.",
                ),
            ),
            View::Hotkey => (
                t("Горячая клавиша", "Toggle shortcut"),
                t(
                    "Нажмите сочетание с Ctrl, Alt или Shift. Esc — отмена.",
                    "Press a combination with Ctrl, Alt or Shift. Escape cancels.",
                ),
            ),
            _ => (
                t("О программе", "About SOCD Desk"),
                if RELEASE_URL.is_some() {
                    t("Новые версии доступны на странице релизов.", "New versions are available on the Releases page.")
                } else {
                    t("Публичная страница загрузки пока не указана.", "The public download page has not been configured.")
                },
            ),
        };
        s.label(
            (78, 114, 570, 25),
            if self.view == View::Welcome {
                format!("SOCD DESK   ·   {} / 3", self.page + 1)
            } else {
                format!("SOCD DESK   ·   {}", env!("CARGO_PKG_VERSION"))
            },
        );
        s.txt((78, 154, 600, 56), title, 28., TEXT, true, false);
        s.txt((78, 216, 592, 92), body, 16., SECOND, false, false);
        match self.view {
            View::Welcome => {
                if self.page == 1 {
                    s.btn(
                        GLOBAL,
                        (80, 322, 112, 38),
                        t("Везде", "Everywhere"),
                        self.cfg.scope == Scope::Everywhere,
                    );
                    s.btn(
                        RUNNING,
                        (204, 322, 174, 38),
                        t("Из запущенных", "Running apps"),
                        false,
                    );
                    s.btn(
                        ADD,
                        (390, 322, 154, 38),
                        t("+ Добавить EXE", "+ Add EXE"),
                        false,
                    );
                    let scope = match self.cfg.scope {
                        Scope::Everywhere => t("Везде", "Everywhere").to_owned(),
                        Scope::Selected if self.cfg.apps.is_empty() => {
                            t("Список пуст", "No applications").into()
                        }
                        Scope::Selected => self.app(),
                    };
                    s.txt((80, 366, 570, 26), scope, 14., SECOND, false, false);
                }
                s.btn(
                    NEXT,
                    (482, 398, 190, 43),
                    if self.page == 2 {
                        t("Начать", "Get started")
                    } else {
                        t("Продолжить", "Continue")
                    },
                    true,
                );
            }
            View::About => {
                s.txt(
                    (78, 306, 593, 30),
                    format!(
                        "{}  ·  {}  ·  {}",
                        env!("CARGO_PKG_VERSION"),
                        env!("SOCD_BUILD"),
                        t("Лицензия в архиве", "See bundled license")
                    ),
                    14.,
                    TEXT,
                    false,
                    false,
                );
                s.btn(
                    FOLDER,
                    (78, 409, 220, 36),
                    t("Папка настроек", "Settings folder"),
                    false,
                );
                s.btn(
                    LICENSE,
                    (307, 409, 151, 36),
                    t("Лицензия", "License"),
                    false,
                );
                if RELEASE_URL.is_some() {
                    s.btn(RELEASES, (78, 361, 140, 38), t("Релизы", "Releases"), false);
                }
                s.btn(
                    COPY,
                    (226, 361, 254, 38),
                    t("Скопировать диагностику", "Copy diagnostics"),
                    false,
                );
                s.btn(SETTINGS, (489, 361, 180, 38), t("Назад", "Back"), true);
            }
            _ => s.btn(CANCEL, (480, 393, 190, 40), t("Отмена", "Cancel"), false),
        }
    }
}
