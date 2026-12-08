use crate::{engine::Mode, runtime::Bindings};

#[derive(Clone, PartialEq, Eq)]
pub struct Config {
    pub bindings: Bindings,
    pub hotkey: u16,
    pub enabled: bool,
    pub english: bool,
    pub beep: bool,
    pub diagnostics: bool,
    pub strict_keyboard: bool,
    pub apps: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            bindings: Bindings::default(),
            hotkey: 0x0679, // Ctrl+Alt+F10 in HOTKEY_CLASS format.
            enabled: true,
            english: false,
            beep: false,
            diagnostics: false,
            strict_keyboard: false,
            apps: Vec::new(),
        }
    }
}

pub const MAX_FILE: u64 = 50_000;

pub fn permitted_scan(scan: u8) -> bool {
    (2..=0x58).contains(&scan) && !matches!(scan, 0x1d | 0x2a | 0x36 | 0x38 | 0x45 | 0x46)
}

fn absolute_windows_path(path: &str) -> bool {
    if let Some(unc) = path.strip_prefix("\\\\") {
        return unc.split('\\').filter(|part| !part.is_empty()).count() >= 2;
    }
    let b = path.as_bytes();
    b.len() > 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/')
}

impl Config {
    pub fn valid(&self) -> bool {
        let keys = self.bindings.scans;
        keys.iter()
            .enumerate()
            .all(|(i, s)| permitted_scan(*s) && !keys[..i].contains(s))
            && self.hotkey as u8 != 0
            && matches!(self.hotkey >> 8, 1..=7)
            && self
                .apps
                .iter()
                .map(|s| s.encode_utf16().count() + 1)
                .sum::<usize>()
                <= 12001
            && self
                .apps
                .iter()
                .all(|p| absolute_windows_path(p) && !p.contains(['\n', '\r', '|', '\0']))
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() as u64 > MAX_FILE {
            return None;
        }
        let text = if let Some(b) = bytes.strip_prefix(&[0xff, 0xfe]) {
            let (pairs, rest) = b.as_chunks::<2>();
            if !rest.is_empty() {
                return None;
            }
            let units: Vec<_> = pairs.iter().copied().map(u16::from_le_bytes).collect();
            String::from_utf16(&units).ok()?
        } else {
            std::str::from_utf8(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
                .ok()?
                .to_owned()
        };
        let mut section = false;
        let mut values = None;
        let mut apps = None;
        let mut strict_keyboard = false;
        for line in text.lines().map(str::trim_start) {
            if line.starts_with('[') {
                section = line.trim_end().eq_ignore_ascii_case("[config]");
            }
            if !section {
                continue;
            }
            if let Some((key, value)) = line.split_once('=') {
                if key.trim().eq_ignore_ascii_case("values") {
                    values = Some(value);
                }
                if key.trim().eq_ignore_ascii_case("strict_keyboard") {
                    strict_keyboard = match value.trim() {
                        "0" => false,
                        "1" => true,
                        _ => return None,
                    };
                }
                if key.trim().eq_ignore_ascii_case("apps") {
                    apps = Some(value);
                }
            }
        }
        let v = values?
            .split_whitespace()
            .map(str::parse::<u16>)
            .collect::<Result<Vec<_>, _>>()
            .ok()?;
        let [a, b, c, d, x, y, hotkey, enabled, english, beep, diagnostics, 1] = v[..] else {
            return None;
        };
        if [enabled, english, beep, diagnostics]
            .into_iter()
            .any(|n| n > 1)
        {
            return None;
        }
        let cfg = Self {
            bindings: Bindings {
                scans: [
                    a.try_into().ok()?,
                    b.try_into().ok()?,
                    c.try_into().ok()?,
                    d.try_into().ok()?,
                ],
                modes: [Mode::from_value(x)?, Mode::from_value(y)?],
            },
            hotkey,
            enabled: enabled != 0,
            english: english != 0,
            beep: beep != 0,
            diagnostics: diagnostics != 0,
            strict_keyboard,
            apps: apps?
                .split('|')
                .filter(|p| !p.is_empty())
                .map(str::to_owned)
                .collect(),
        };
        cfg.valid().then_some(cfg)
    }

    pub fn encode(&self) -> Vec<u8> {
        let [a, b, c, d] = self.bindings.scans;
        let [x, y] = self.bindings.modes.map(|m| m as u8);
        let text = format!(
            "\u{feff}[config]\r\nvalues={a} {b} {c} {d} {x} {y} {} {} {} {} {} 1\r\napps={}\r\nstrict_keyboard={}\r\n",
            self.hotkey,
            u8::from(self.enabled),
            u8::from(self.english),
            u8::from(self.beep),
            u8::from(self.diagnostics),
            self.apps.join("|"),
            u8::from(self.strict_keyboard)
        );
        text.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_bom_roundtrip_and_validation() {
        let legacy = "\u{feff}[config]\r\nvalues=30 32 17 31 2 0 1656 0 1 1 1 1\r\napps=C:\\Игры\\game.exe|D:\\test.exe\r\n";
        let bytes: Vec<_> = legacy.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let mut config = Config::decode(&bytes).unwrap();
        assert!(!config.strict_keyboard);
        config.strict_keyboard = true;
        assert_eq!(config.bindings.modes, [Mode::Neutral, Mode::Off]);
        assert_eq!(config.apps[0], "C:\\Игры\\game.exe");
        assert!(!config.enabled);
        assert!(config.english && config.beep && config.diagnostics);
        assert!(Config::decode(&config.encode()).is_some_and(|c| c == config));
        assert!(Config::decode(&bytes[..bytes.len() - 1]).is_none());
        assert!(
            Config::decode(b"[config]\nvalues=30 30 17 31 2 1 1656 0 0 0 0 1\napps=\n").is_none()
        );
    }
}
