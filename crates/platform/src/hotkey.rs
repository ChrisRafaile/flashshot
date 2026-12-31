#[cfg(any(target_os = "linux", target_os = "windows"))]
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
#[cfg(any(target_os = "linux", target_os = "windows"))]
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
#[cfg(any(target_os = "linux", target_os = "windows"))]
use std::ffi::OsStr;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HotkeyStatus {
    Registered(String),
    DelegatedToCompositor(String),
    Unavailable(String),
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
pub struct GlobalHotkeyGuard {
    manager: GlobalHotKeyManager,
    hotkey: HotKey,
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
impl Drop for GlobalHotkeyGuard {
    fn drop(&mut self) {
        let _ = self.manager.unregister(self.hotkey);
    }
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub struct GlobalHotkeyGuard;

#[cfg(any(target_os = "linux", target_os = "windows"))]
fn is_wayland_session(wayland_display: Option<&OsStr>) -> bool {
    wayland_display.is_some_and(|value| !value.is_empty())
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
fn parse_key_code(token: &str) -> Result<(Code, String), String> {
    let lower = token.to_ascii_lowercase();
    match lower.as_str() {
        "printscreen" | "print" | "prtsc" | "prtscn" => {
            return Ok((Code::PrintScreen, "PrintScreen".into()))
        }
        "delete" | "del" | "supr" => return Ok((Code::Delete, "Delete".into())),
        "insert" | "ins" => return Ok((Code::Insert, "Insert".into())),
        "f1" => return Ok((Code::F1, "F1".into())),
        "f2" => return Ok((Code::F2, "F2".into())),
        "f3" => return Ok((Code::F3, "F3".into())),
        "f4" => return Ok((Code::F4, "F4".into())),
        "f5" => return Ok((Code::F5, "F5".into())),
        "f6" => return Ok((Code::F6, "F6".into())),
        "f7" => return Ok((Code::F7, "F7".into())),
        "f8" => return Ok((Code::F8, "F8".into())),
        "f9" => return Ok((Code::F9, "F9".into())),
        "f10" => return Ok((Code::F10, "F10".into())),
        "f11" => return Ok((Code::F11, "F11".into())),
        "f12" => return Ok((Code::F12, "F12".into())),
        _ => {}
    }

    if token.len() == 1 {
        let ch = token.as_bytes()[0].to_ascii_uppercase() as char;
        let code = match ch {
            'A' => Code::KeyA,
            'B' => Code::KeyB,
            'C' => Code::KeyC,
            'D' => Code::KeyD,
            'E' => Code::KeyE,
            'F' => Code::KeyF,
            'G' => Code::KeyG,
            'H' => Code::KeyH,
            'I' => Code::KeyI,
            'J' => Code::KeyJ,
            'K' => Code::KeyK,
            'L' => Code::KeyL,
            'M' => Code::KeyM,
            'N' => Code::KeyN,
            'O' => Code::KeyO,
            'P' => Code::KeyP,
            'Q' => Code::KeyQ,
            'R' => Code::KeyR,
            'S' => Code::KeyS,
            'T' => Code::KeyT,
            'U' => Code::KeyU,
            'V' => Code::KeyV,
            'W' => Code::KeyW,
            'X' => Code::KeyX,
            'Y' => Code::KeyY,
            'Z' => Code::KeyZ,
            '0' => Code::Digit0,
            '1' => Code::Digit1,
            '2' => Code::Digit2,
            '3' => Code::Digit3,
            '4' => Code::Digit4,
            '5' => Code::Digit5,
            '6' => Code::Digit6,
            '7' => Code::Digit7,
            '8' => Code::Digit8,
            '9' => Code::Digit9,
            _ => return Err(format!("unsupported hotkey key: {token}")),
        };
        return Ok((code, ch.to_string()));
    }

    Err(format!("unsupported hotkey key: {token}"))
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
fn parse_hotkey_parts(spec: &str) -> Result<(HotKey, String), String> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return Err("hotkey specification cannot be empty".into());
    }

    let mut modifiers = Modifiers::empty();
    let mut key: Option<(Code, String)> = None;

    for raw_part in trimmed.split('+') {
        let part = raw_part.trim();
        if part.is_empty() {
            return Err(format!("empty token in hotkey specification: {spec}"));
        }
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => modifiers |= Modifiers::CONTROL,
            "shift" => modifiers |= Modifiers::SHIFT,
            "alt" => modifiers |= Modifiers::ALT,
            "super" | "meta" | "win" | "cmd" => modifiers |= Modifiers::META,
            _ => {
                if key.is_some() {
                    return Err(format!(
                        "multiple primary keys in hotkey specification: {spec}"
                    ));
                }
                key = Some(parse_key_code(part)?);
            }
        }
    }

    let (code, key_label) =
        key.ok_or_else(|| format!("missing primary key in hotkey specification: {spec}"))?;

    let mut labels = Vec::new();
    if modifiers.contains(Modifiers::CONTROL) {
        labels.push("Ctrl");
    }
    if modifiers.contains(Modifiers::ALT) {
        labels.push("Alt");
    }
    if modifiers.contains(Modifiers::META) {
        labels.push("Super");
    }
    if modifiers.contains(Modifiers::SHIFT) {
        labels.push("Shift");
    }
    labels.push(&key_label);

    let mods = if modifiers.is_empty() {
        None
    } else {
        Some(modifiers)
    };
    Ok((HotKey::new(mods, code), labels.join("+")))
}

/// Parses a human-readable hotkey string such as `PrintScreen` or `Ctrl+Shift+S`.
#[cfg(any(target_os = "linux", target_os = "windows"))]
pub fn parse_global_hotkey(spec: &str) -> Result<HotKey, String> {
    parse_hotkey_parts(spec).map(|(hotkey, _)| hotkey)
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
fn wayland_delegation_status() -> HotkeyStatus {
    HotkeyStatus::DelegatedToCompositor(
        "Wayland compositor handles global shortcuts; bind PrintScreen to `flashshot capture`"
            .into(),
    )
}

/// Registers a global hotkey when supported by the current display server.
/// On Linux Wayland sessions, global shortcut registration is delegated cleanly
/// to the desktop compositor without failing.
#[cfg(any(target_os = "linux", target_os = "windows"))]
pub fn register_global_hotkey(spec: &str) -> (Option<GlobalHotkeyGuard>, HotkeyStatus) {
    #[cfg(target_os = "linux")]
    if is_wayland_session(std::env::var_os("WAYLAND_DISPLAY").as_deref()) {
        return (None, wayland_delegation_status());
    }

    let (hotkey, canonical) = match parse_hotkey_parts(spec) {
        Ok(parsed) => parsed,
        Err(error) => return (None, HotkeyStatus::Unavailable(error)),
    };

    let manager = match GlobalHotKeyManager::new() {
        Ok(manager) => manager,
        Err(error) => {
            return (
                None,
                HotkeyStatus::Unavailable(format!("failed to initialize hotkey manager: {error}")),
            )
        }
    };

    if let Err(error) = manager.register(hotkey) {
        return (
            None,
            HotkeyStatus::Unavailable(format!("failed to register hotkey {canonical}: {error}")),
        );
    }

    (
        Some(GlobalHotkeyGuard { manager, hotkey }),
        HotkeyStatus::Registered(canonical),
    )
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn register_global_hotkey(_spec: &str) -> (Option<GlobalHotkeyGuard>, HotkeyStatus) {
    (
        None,
        HotkeyStatus::Unavailable("global hotkeys are supported on Linux and Windows".into()),
    )
}

/// Returns `true` if a matching pressed event is currently queued.
#[cfg(any(target_os = "linux", target_os = "windows"))]
pub fn try_recv_hotkey_press(guard: &GlobalHotkeyGuard) -> bool {
    let target_id = guard.hotkey.id();
    while let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
        if event.state == HotKeyState::Pressed && event.id == target_id {
            return true;
        }
    }
    false
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn try_recv_hotkey_press(_guard: &GlobalHotkeyGuard) -> bool {
    false
}

#[cfg(all(test, any(target_os = "linux", target_os = "windows")))]
mod tests {
    use super::*;

    #[test]
    fn parses_print_screen_aliases() {
        for alias in ["PrintScreen", "print", "PrtSc", "printscreen"] {
            let (hotkey, canonical) = parse_hotkey_parts(alias).expect("valid PrintScreen alias");
            assert_eq!(hotkey, HotKey::new(None, Code::PrintScreen));
            assert_eq!(canonical, "PrintScreen");
        }
    }

    #[test]
    fn parses_modifier_combos_case_insensitively() {
        let (ctrl_shift_s, label) = parse_hotkey_parts("ctrl+shift+s").expect("valid combo");
        assert_eq!(
            ctrl_shift_s,
            HotKey::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::KeyS)
        );
        assert_eq!(label, "Ctrl+Shift+S");

        let (super_shift_p, label) =
            parse_hotkey_parts("Super + Shift + p").expect("valid super combo");
        assert_eq!(
            super_shift_p,
            HotKey::new(Some(Modifiers::META | Modifiers::SHIFT), Code::KeyP)
        );
        assert_eq!(label, "Super+Shift+P");

        let (f12, label) = parse_hotkey_parts("f12").expect("valid F12");
        assert_eq!(f12, HotKey::new(None, Code::F12));
        assert_eq!(label, "F12");

        let (digit, label) = parse_hotkey_parts("Alt+5").expect("valid Alt+5");
        assert_eq!(digit, HotKey::new(Some(Modifiers::ALT), Code::Digit5));
        assert_eq!(label, "Alt+5");
    }

    #[test]
    fn parses_delete_insert_and_function_keys() {
        for alias in ["Delete", "del", "Supr", "DELETE"] {
            let (hk, label) = parse_hotkey_parts(alias).expect("valid delete alias");
            assert_eq!(hk, HotKey::new(None, Code::Delete));
            assert_eq!(label, "Delete");
        }
        let (ctrl_del, label) = parse_hotkey_parts("Ctrl+Shift+Del").expect("valid ctrl+shift+del");
        assert_eq!(
            ctrl_del,
            HotKey::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::Delete)
        );
        assert_eq!(label, "Ctrl+Shift+Delete");

        for alias in ["Insert", "ins", "INSERT"] {
            let (hk, label) = parse_hotkey_parts(alias).expect("valid insert alias");
            assert_eq!(hk, HotKey::new(None, Code::Insert));
            assert_eq!(label, "Insert");
        }

        let expected_f = [
            ("F1", Code::F1),
            ("F2", Code::F2),
            ("F3", Code::F3),
            ("F4", Code::F4),
            ("F5", Code::F5),
            ("F6", Code::F6),
            ("F7", Code::F7),
            ("F8", Code::F8),
            ("F9", Code::F9),
            ("F10", Code::F10),
            ("F11", Code::F11),
            ("F12", Code::F12),
        ];
        for (name, code) in expected_f {
            let (hk, label) = parse_hotkey_parts(&name.to_ascii_lowercase()).expect("valid f-key");
            assert_eq!(hk, HotKey::new(None, code));
            assert_eq!(label, name);
        }
    }

    #[test]
    fn rejects_invalid_hotkey_specs() {
        assert!(parse_global_hotkey("").is_err());
        assert!(parse_global_hotkey("   ").is_err());
        assert!(parse_global_hotkey("Ctrl+").is_err());
        assert!(parse_global_hotkey("Ctrl+Shift").is_err());
        assert!(parse_global_hotkey("Ctrl+UnknownKey").is_err());
        assert!(parse_global_hotkey("A+B").is_err());
        assert!(parse_global_hotkey("F13").is_err());
    }

    #[test]
    fn detects_wayland_delegation() {
        assert!(is_wayland_session(Some(OsStr::new("wayland-0"))));
        assert!(!is_wayland_session(Some(OsStr::new(""))));
        assert!(!is_wayland_session(None));

        match wayland_delegation_status() {
            HotkeyStatus::DelegatedToCompositor(msg) => {
                assert!(msg.contains("flashshot capture"));
            }
            other => panic!("expected DelegatedToCompositor, got {other:?}"),
        }
    }
}
