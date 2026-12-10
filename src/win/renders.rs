use super::{
    canvas,
    input::Status,
    scene::{Display, View},
};
use crate::{config::Config, probe::ResultState};
pub fn initial(cfg: Config) -> Display {
    Display {
        view: View::Home,
        cfg,
        status: Status::Starting,
        elevation_available: false,
        names: ["A", "D", "W", "S"].map(str::to_owned),
        down: 0,
        output: 0,
        startup: false,
        settings_dirty: false,
        notice: String::new(),
        order: 0,
        expected: Vec::new(),
        received: Vec::new(),
        result: ResultState::Idle,
        counters: [0; 3],
        timing: "—".into(),
        page: 0,
        focus: 0,
        capture: None,
        hot_label: "Ctrl + Alt + F10".into(),
        selected_app: 0,
        nav_indicator: None,
        pointer: None,
    }
}
pub fn run(dir: &std::path::Path) -> i32 {
    let Some(_session) = canvas::Session::start() else {
        return 2;
    };
    if std::fs::create_dir_all(dir).is_err() {
        return 2;
    }
    for english in [false, true] {
        let lang = if english { "en" } else { "ru" };
        for pct in [100, 125, 150, 200] {
            for (name, status, view) in [
                ("home", Status::Active, View::Home),
                ("check", Status::Active, View::Check),
                ("check-idle", Status::Active, View::Check),
                ("check-running", Status::Active, View::Check),
                ("check-mismatch", Status::Active, View::Check),
                ("check-interrupted", Status::Active, View::Check),
                ("settings", Status::Settings, View::Settings),
                ("settings-focus", Status::Settings, View::Settings),
                ("settings-high-contrast", Status::Settings, View::Settings),
                ("off", Status::Off, View::Home),
                ("connecting", Status::Starting, View::Home),
                ("awaiting", Status::AwaitingInput, View::Home),
                ("outside", Status::Outside, View::Home),
                ("privilege", Status::Privilege, View::Home),
                ("hook", Status::Hook, View::Home),
                ("remote", Status::Remote, View::Home),
                ("desktop", Status::Desktop, View::Home),
                ("no-keyboard", Status::NoKeyboard, View::Home),
                ("multiple-keyboards", Status::Multiple, View::Home),
                ("shared-key", Status::SharedKey, View::Home),
                ("monitoring", Status::Monitoring, View::Home),
                ("held", Status::Held, View::Home),
                ("delivery", Status::Delivery, View::Home),
                ("pairs-off", Status::PairsOff, View::Home),
                ("shortcut-conflict", Status::Settings, View::Settings),
                ("write-failure", Status::Settings, View::Settings),
                ("shortcut-edit", Status::Settings, View::Hotkey),
                ("rebind", Status::Settings, View::Hotkey),
                ("welcome-1", Status::Starting, View::Welcome),
                ("welcome-2", Status::Starting, View::Welcome),
                ("welcome-3", Status::Starting, View::Welcome),
                ("about", Status::Active, View::About),
                ("tray-menu", Status::Active, View::TrayMenu),
            ] {
                let mut d = initial(Config::default());
                d.view = view;
                d.cfg.english = english;
                d.cfg.enabled = status != Status::Off;
                d.status = status;
                d.cfg.apps = vec![r"C:\Example\game.exe".into()];
                d.startup = true;
                d.settings_dirty = view == View::Settings;
                if name == "pairs-off" {
                    d.cfg.bindings.modes = [crate::engine::Mode::Off; 2];
                }
                if name == "rebind" {
                    d.capture = Some(0);
                }
                if name == "home" {
                    d.down = 3;
                    d.output = 2;
                }
                if view == View::Check {
                    d.expected = ["A↓", "A↑", "D↓", "D↑", "A↓", "A↑"]
                        .map(str::to_owned)
                        .to_vec();
                    match name {
                        "check" => {
                            d.received = d.expected.clone();
                            d.result = ResultState::Passed;
                        }
                        "check-mismatch" => {
                            d.received = ["A↓", "D↓"].map(str::to_owned).to_vec();
                            d.result = ResultState::Mismatch;
                        }
                        "check-running" => {
                            d.received = ["A↓", "A↑", "D↓"].map(str::to_owned).to_vec();
                            d.result = ResultState::Running;
                        }
                        "check-interrupted" => {
                            d.received = vec!["A↓".into()];
                            d.result = ResultState::Interrupted;
                        }
                        _ => {}
                    }
                }
                if matches!(name, "settings-focus" | "settings-high-contrast") {
                    d.focus = super::scene::APPLY;
                }
                if name == "shortcut-conflict" {
                    d.notice = d
                        .tr(
                            "Эта горячая клавиша недоступна",
                            "That shortcut is unavailable",
                        )
                        .into()
                }
                if name == "write-failure" {
                    d.notice = d
                        .tr(
                            "Не удалось записать файл настроек",
                            "Could not write settings",
                        )
                        .into()
                }
                d.page = match name {
                    "welcome-2" => 1,
                    "welcome-3" => 2,
                    _ => 0,
                };
                let path = dir.join(format!("{lang}-{pct}-{name}.png"));
                if !canvas::bitmap(
                    &d.scene().marks,
                    pct as f32 / 100.,
                    name == "settings-high-contrast",
                )
                .is_some_and(|img| img.png(&path))
                {
                    return 2;
                }
            }
        }
    }
    0
}
