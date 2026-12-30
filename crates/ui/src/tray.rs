use crate::i18n::{strings, Lang};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayAction {
    NewCapture,
    FullScreen,
    OpenSettings,
    Quit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrayLabels {
    pub new_capture: &'static str,
    pub full_screen: &'static str,
    pub settings: &'static str,
    pub quit: &'static str,
    pub tooltip: &'static str,
}

pub fn tray_menu_labels(lang: Lang) -> TrayLabels {
    let s = strings(lang);
    TrayLabels {
        new_capture: s.tray_new_capture,
        full_screen: s.tray_full_screen,
        settings: s.tray_settings,
        quit: s.tray_quit,
        tooltip: s.tray_tooltip,
    }
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
mod platform {
    use super::{tray_menu_labels, TrayAction};
    use crate::i18n::Lang;
    use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
    use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

    pub struct SystemTray {
        _tray: TrayIcon,
        new_capture_id: MenuId,
        full_screen_id: MenuId,
        settings_id: MenuId,
        quit_id: MenuId,
    }

    impl SystemTray {
        pub fn try_recv_action(&self) -> Option<TrayAction> {
            while let Ok(event) = MenuEvent::receiver().try_recv() {
                if event.id == self.new_capture_id {
                    return Some(TrayAction::NewCapture);
                } else if event.id == self.full_screen_id {
                    return Some(TrayAction::FullScreen);
                } else if event.id == self.settings_id {
                    return Some(TrayAction::OpenSettings);
                } else if event.id == self.quit_id {
                    return Some(TrayAction::Quit);
                }
            }
            None
        }
    }

    fn load_tray_icon() -> Result<Icon, String> {
        let bytes = include_bytes!("../../../assets/flashshot.png");
        let decoded = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
            .map_err(|error| format!("failed to decode tray icon PNG: {error}"))?
            .into_rgba8();
        let (width, height) = decoded.dimensions();
        Icon::from_rgba(decoded.into_raw(), width, height)
            .map_err(|error| format!("failed to build tray icon: {error}"))
    }

    pub fn create_tray(lang: Lang) -> Result<SystemTray, String> {
        let labels = tray_menu_labels(lang);
        let menu = Menu::new();
        let new_capture = MenuItem::new(labels.new_capture, true, None);
        let full_screen = MenuItem::new(labels.full_screen, true, None);
        let settings = MenuItem::new(labels.settings, true, None);
        let separator = PredefinedMenuItem::separator();
        let quit = MenuItem::new(labels.quit, true, None);

        let new_capture_id = new_capture.id().clone();
        let full_screen_id = full_screen.id().clone();
        let settings_id = settings.id().clone();
        let quit_id = quit.id().clone();

        menu.append(&new_capture)
            .and_then(|()| menu.append(&full_screen))
            .and_then(|()| menu.append(&settings))
            .and_then(|()| menu.append(&separator))
            .and_then(|()| menu.append(&quit))
            .map_err(|error| format!("failed to populate tray menu: {error}"))?;

        let icon = load_tray_icon()?;
        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip(labels.tooltip)
            .with_icon(icon)
            .build()
            .map_err(|error| format!("failed to create system tray: {error}"))?;

        Ok(SystemTray {
            _tray: tray,
            new_capture_id,
            full_screen_id,
            settings_id,
            quit_id,
        })
    }
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
mod platform {
    use super::TrayAction;
    use crate::i18n::Lang;

    pub struct SystemTray;

    impl SystemTray {
        pub fn try_recv_action(&self) -> Option<TrayAction> {
            None
        }
    }

    pub fn create_tray(_lang: Lang) -> Result<SystemTray, String> {
        Err("system tray is currently supported on Linux and Windows".into())
    }
}

pub use platform::{create_tray, SystemTray};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn returns_localized_tray_menu_labels() {
        let en = tray_menu_labels(Lang::En);
        assert_eq!(en.new_capture, "New capture");
        assert_eq!(en.full_screen, "Full screen");
        assert_eq!(en.settings, "Hotkey / Settings");
        assert_eq!(en.quit, "Quit");
        assert_eq!(en.tooltip, "Flashshot");

        let es = tray_menu_labels(Lang::Es);
        assert_eq!(es.new_capture, "Nueva captura");
        assert_eq!(es.full_screen, "Pantalla completa");
        assert_eq!(es.settings, "Atajo / Configuración");
        assert_eq!(es.quit, "Salir");
        assert_eq!(es.tooltip, "Flashshot");
    }
}
