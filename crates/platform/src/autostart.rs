use std::path::{Path, PathBuf};

#[cfg(target_os = "linux")]
const AUTOSTART_FILE_NAME: &str = "flashshot.desktop";
#[cfg(target_os = "windows")]
const WINDOWS_RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(target_os = "windows")]
const WINDOWS_RUN_VALUE: &str = "Flashshot";

/// Builds the XDG autostart `.desktop` entry launching `<exe> tray`.
pub fn desktop_entry_content(exe_path: &Path) -> String {
    let exe = exe_path.to_string_lossy().replace('"', "\\\"");
    format!(
        "[Desktop Entry]\n\
Type=Application\n\
Name=Flashshot\n\
Comment=Minimal screenshot and annotation tool\n\
Exec=\"{exe}\" tray\n\
Icon=flashshot\n\
Terminal=false\n\
Categories=Utility;Graphics;\n\
X-GNOME-Autostart-enabled=true\n"
    )
}

/// Writes `flashshot.desktop` inside `dir`, creating `dir` if needed.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn enable_autostart_in_dir(dir: &Path, exe_path: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|error| {
        format!(
            "failed to create autostart directory {}: {error}",
            dir.display()
        )
    })?;
    let path = dir.join("flashshot.desktop");
    std::fs::write(&path, desktop_entry_content(exe_path)).map_err(|error| {
        format!(
            "failed to write autostart entry {}: {error}",
            path.display()
        )
    })?;
    Ok(path)
}

/// Removes `flashshot.desktop` from `dir`. Returns `Ok(true)` if removed.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn disable_autostart_in_dir(dir: &Path) -> Result<bool, String> {
    let path = dir.join("flashshot.desktop");
    match std::fs::remove_file(&path) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(format!(
            "failed to remove autostart entry {}: {error}",
            path.display()
        )),
    }
}

#[cfg(target_os = "linux")]
fn autostart_dir() -> Result<PathBuf, String> {
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(xdg).join("autostart"));
    }
    if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(home).join(".config").join("autostart"));
    }
    Err("could not determine autostart directory (neither XDG_CONFIG_HOME nor HOME is set)".into())
}

#[cfg(target_os = "linux")]
pub fn enable_autostart(exe_path: &Path) -> Result<PathBuf, String> {
    let dir = autostart_dir()?;
    enable_autostart_in_dir(&dir, exe_path)
}

#[cfg(target_os = "linux")]
pub fn disable_autostart() -> Result<bool, String> {
    let dir = autostart_dir()?;
    disable_autostart_in_dir(&dir)
}

#[cfg(target_os = "linux")]
pub fn autostart_enabled() -> bool {
    autostart_dir()
        .map(|dir| dir.join(AUTOSTART_FILE_NAME).is_file())
        .unwrap_or(false)
}

#[cfg(target_os = "windows")]
pub fn enable_autostart(exe_path: &Path) -> Result<PathBuf, String> {
    let command = format!("\"{}\" tray", exe_path.to_string_lossy());
    let output = std::process::Command::new("reg.exe")
        .args([
            "add",
            WINDOWS_RUN_KEY,
            "/v",
            WINDOWS_RUN_VALUE,
            "/t",
            "REG_SZ",
            "/d",
            &command,
            "/f",
        ])
        .output()
        .map_err(|error| format!("failed to run reg.exe: {error}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("failed to enable autostart: {}", stderr.trim()));
    }
    Ok(PathBuf::from(format!(
        r"{WINDOWS_RUN_KEY}\{WINDOWS_RUN_VALUE}"
    )))
}

#[cfg(target_os = "windows")]
pub fn disable_autostart() -> Result<bool, String> {
    if !autostart_enabled() {
        return Ok(false);
    }
    let output = std::process::Command::new("reg.exe")
        .args(["delete", WINDOWS_RUN_KEY, "/v", WINDOWS_RUN_VALUE, "/f"])
        .output()
        .map_err(|error| format!("failed to run reg.exe: {error}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("failed to disable autostart: {}", stderr.trim()));
    }
    Ok(true)
}

#[cfg(target_os = "windows")]
pub fn autostart_enabled() -> bool {
    std::process::Command::new("reg.exe")
        .args(["query", WINDOWS_RUN_KEY, "/v", WINDOWS_RUN_VALUE])
        .output()
        .is_ok_and(|output| output.status.success())
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn enable_autostart(_exe_path: &Path) -> Result<PathBuf, String> {
    Err("autostart is currently supported on Linux and Windows".into())
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn disable_autostart() -> Result<bool, String> {
    Err("autostart is currently supported on Linux and Windows".into())
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn autostart_enabled() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!("flashshot-{label}-{}-{nanos}", std::process::id()))
    }

    #[test]
    fn builds_valid_desktop_entry_content() {
        let content = desktop_entry_content(Path::new("/usr/local/bin/flashshot"));
        assert!(content.contains("[Desktop Entry]"));
        assert!(content.contains("Type=Application"));
        assert!(content.contains("Name=Flashshot"));
        assert!(content.contains("Exec=\"/usr/local/bin/flashshot\" tray"));
        assert!(content.contains("Icon=flashshot"));
        assert!(content.contains("Terminal=false"));
        assert!(content.contains("X-GNOME-Autostart-enabled=true"));
    }

    #[test]
    fn enable_and_disable_autostart_in_dir_roundtrip() {
        let dir = unique_temp_dir("autostart");
        let exe = Path::new("/opt/flashshot/flashshot");

        let entry_path = enable_autostart_in_dir(&dir, exe).expect("enable should succeed");
        assert!(entry_path.is_file());
        let written = std::fs::read_to_string(&entry_path).expect("entry should be readable");
        assert!(written.contains("Exec=\"/opt/flashshot/flashshot\" tray"));

        assert!(disable_autostart_in_dir(&dir).expect("disable should remove entry"));
        assert!(!entry_path.exists());
        assert!(!disable_autostart_in_dir(&dir).expect("second disable should return false"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
