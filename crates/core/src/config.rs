//! Pure-`std` configuration storage and hotkey specification parsing.

use std::fmt;
use std::path::PathBuf;

pub const DEFAULT_HOTKEY: &str = "PrintScreen";

/// Persistent user preferences stored in `config.toml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppConfig {
    pub hotkey: String,
    pub lang: Option<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            hotkey: DEFAULT_HOTKEY.into(),
            lang: None,
        }
    }
}

/// Non-modifier key component of a global hotkey binding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyKey {
    PrintScreen,
    Delete,
    Insert,
    Char(char),
    Digit(u8),
    F(u8),
}

/// Parsed global hotkey combination with canonical formatting support.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HotkeySpec {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub super_key: bool,
    pub key: HotkeyKey,
}

impl fmt::Display for HotkeySpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts: Vec<String> = Vec::with_capacity(5);
        if self.ctrl {
            parts.push("Ctrl".into());
        }
        if self.shift {
            parts.push("Shift".into());
        }
        if self.alt {
            parts.push("Alt".into());
        }
        if self.super_key {
            parts.push("Super".into());
        }
        match self.key {
            HotkeyKey::PrintScreen => parts.push("PrintScreen".into()),
            HotkeyKey::Delete => parts.push("Delete".into()),
            HotkeyKey::Insert => parts.push("Insert".into()),
            HotkeyKey::Char(c) => parts.push(c.to_ascii_uppercase().to_string()),
            HotkeyKey::Digit(d) => parts.push(d.to_string()),
            HotkeyKey::F(n) => parts.push(format!("F{n}")),
        }
        f.write_str(&parts.join("+"))
    }
}

/// Parses a case-insensitive hotkey combo such as `"PrintScreen"`, `"Ctrl+Shift+S"`,
/// `"Alt+Shift+P"`, `"Super+Shift+S"`, `"F1"`..`"F12"`, single letters `A`..`Z`, or digits `0`..`9`.
pub fn parse_hotkey(input: &str) -> Result<HotkeySpec, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("hotkey cannot be empty".into());
    }

    let mut ctrl = false;
    let mut shift = false;
    let mut alt = false;
    let mut super_key = false;
    let mut key: Option<HotkeyKey> = None;

    for raw_part in trimmed.split('+') {
        let part = raw_part.trim();
        if part.is_empty() {
            return Err(format!("invalid hotkey '{input}': empty token"));
        }
        let lower = part.to_ascii_lowercase();
        match lower.as_str() {
            "ctrl" | "control" => ctrl = true,
            "shift" => shift = true,
            "alt" => alt = true,
            "super" | "meta" | "win" | "cmd" => super_key = true,
            "printscreen" | "print" | "prtsc" | "prtscn" => {
                if key.replace(HotkeyKey::PrintScreen).is_some() {
                    return Err(format!("invalid hotkey '{input}': multiple keys"));
                }
            }
            "delete" | "del" | "supr" => {
                if key.replace(HotkeyKey::Delete).is_some() {
                    return Err(format!("invalid hotkey '{input}': multiple keys"));
                }
            }
            "insert" | "ins" => {
                if key.replace(HotkeyKey::Insert).is_some() {
                    return Err(format!("invalid hotkey '{input}': multiple keys"));
                }
            }
            _ => {
                let parsed = parse_single_key(&lower)
                    .ok_or_else(|| format!("unknown hotkey token '{part}' in '{input}'"))?;
                if key.replace(parsed).is_some() {
                    return Err(format!("invalid hotkey '{input}': multiple keys"));
                }
            }
        }
    }

    let key = key.ok_or_else(|| format!("invalid hotkey '{input}': missing trigger key"))?;
    Ok(HotkeySpec {
        ctrl,
        shift,
        alt,
        super_key,
        key,
    })
}

fn parse_single_key(lower: &str) -> Option<HotkeyKey> {
    if lower.len() == 1 {
        let b = lower.as_bytes()[0];
        if b.is_ascii_alphabetic() {
            return Some(HotkeyKey::Char((b as char).to_ascii_uppercase()));
        }
        if b.is_ascii_digit() {
            return Some(HotkeyKey::Digit(b - b'0'));
        }
        return None;
    }
    if let Some(num_str) = lower.strip_prefix('f') {
        if let Ok(n) = num_str.parse::<u8>() {
            if (1..=12).contains(&n) {
                return Some(HotkeyKey::F(n));
            }
        }
    }
    None
}

/// Parses a minimal subset of TOML (`key = "value"` / `key = 'value'`, `#` comments).
pub fn parse_config_toml(content: &str) -> AppConfig {
    let mut cfg = AppConfig::default();

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
            continue;
        }
        let Some((key, raw_val)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let val = strip_inline_comment(raw_val.trim());
        let parsed = unquote_toml_string(val);
        if parsed.is_empty() {
            continue;
        }

        match key {
            "hotkey" => cfg.hotkey = parsed,
            "lang" => cfg.lang = Some(parsed),
            _ => {}
        }
    }

    cfg
}

fn strip_inline_comment(raw: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;

    for (idx, ch) in raw.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_double {
            match ch {
                '\\' => escaped = true,
                '"' => in_double = false,
                _ => {}
            }
        } else if in_single {
            if ch == '\'' {
                in_single = false;
            }
        } else {
            match ch {
                '"' => in_double = true,
                '\'' => in_single = true,
                '#' => return raw[..idx].trim(),
                _ => {}
            }
        }
    }
    raw.trim()
}

fn unquote_toml_string(val: &str) -> String {
    if let Some(inner) = val.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                match chars.next() {
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('t') => out.push('\t'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => out.push('\\'),
                }
            } else {
                out.push(ch);
            }
        }
        out
    } else if let Some(inner) = val.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
        inner.to_string()
    } else {
        val.to_string()
    }
}

fn escape_toml_string(val: &str) -> String {
    let mut out = String::with_capacity(val.len());
    for ch in val.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

/// Serializes `AppConfig` to TOML text.
pub fn format_config_toml(cfg: &AppConfig) -> String {
    let mut out = format!("hotkey = \"{}\"\n", escape_toml_string(&cfg.hotkey));
    if let Some(lang) = &cfg.lang {
        out.push_str(&format!("lang = \"{}\"\n", escape_toml_string(lang)));
    }
    out
}

/// Resolves the platform-appropriate configuration file path.
pub fn config_path() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("APPDATA").filter(|v| !v.is_empty()) {
            return PathBuf::from(appdata).join("flashshot").join("config.toml");
        }
        PathBuf::from("flashshot.toml")
    }

    #[cfg(not(target_os = "windows"))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(xdg).join("flashshot").join("config.toml");
        }
        if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(home)
                .join(".config")
                .join("flashshot")
                .join("config.toml");
        }
        PathBuf::from("flashshot.toml")
    }
}

/// Loads `AppConfig` from `config_path()`, returning defaults if missing or unreadable.
pub fn load_config() -> AppConfig {
    let path = config_path();
    match std::fs::read_to_string(path) {
        Ok(content) => parse_config_toml(&content),
        Err(_) => AppConfig::default(),
    }
}

/// Persists `AppConfig` to `config_path()`, creating parent directories when needed.
pub fn save_config(cfg: &AppConfig) -> Result<PathBuf, String> {
    let path = config_path();
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
    }
    let content = format_config_toml(cfg);
    std::fs::write(&path, content).map_err(|err| err.to_string())?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_formats_hotkeys_canonically() {
        let cases = [
            ("PrintScreen", "PrintScreen"),
            ("print", "PrintScreen"),
            ("PrtSc", "PrintScreen"),
            ("Delete", "Delete"),
            ("del", "Delete"),
            ("Supr", "Delete"),
            ("Ctrl+Shift+Del", "Ctrl+Shift+Delete"),
            ("Insert", "Insert"),
            ("ins", "Insert"),
            ("Alt+Ins", "Alt+Insert"),
            ("ctrl+shift+s", "Ctrl+Shift+S"),
            ("ALT + shift + p", "Shift+Alt+P"),
            ("Super+Shift+S", "Shift+Super+S"),
            ("f1", "F1"),
            ("f2", "F2"),
            ("f3", "F3"),
            ("f4", "F4"),
            ("f5", "F5"),
            ("f6", "F6"),
            ("f7", "F7"),
            ("f8", "F8"),
            ("f9", "F9"),
            ("f10", "F10"),
            ("f11", "F11"),
            ("F12", "F12"),
            ("ctrl+9", "Ctrl+9"),
        ];
        for (input, expected) in cases {
            let parsed = parse_hotkey(input).unwrap_or_else(|e| panic!("{input}: {e}"));
            assert_eq!(parsed.to_string(), expected);
            assert_eq!(parse_hotkey(&parsed.to_string()), Ok(parsed));
        }
    }

    #[test]
    fn rejects_invalid_hotkeys() {
        for bad in [
            "",
            "   ",
            "Ctrl+",
            "Ctrl+Shift",
            "Ctrl+Unknown",
            "F0",
            "F13",
            "A+B",
            "+A",
        ] {
            assert!(parse_hotkey(bad).is_err(), "expected error for '{bad}'");
        }
    }

    #[test]
    fn roundtrips_config_toml_and_handles_comments() {
        let cfg = AppConfig {
            hotkey: "Ctrl+Shift+S".into(),
            lang: Some("es".into()),
        };
        let toml = format_config_toml(&cfg);
        assert_eq!(parse_config_toml(&toml), cfg);

        let with_comments = "# Flashshot config\nhotkey = 'Alt+Shift+P' # capture\nlang = \"en\"\n";
        assert_eq!(
            parse_config_toml(with_comments),
            AppConfig {
                hotkey: "Alt+Shift+P".into(),
                lang: Some("en".into()),
            }
        );

        assert_eq!(parse_config_toml(""), AppConfig::default());
    }
}
