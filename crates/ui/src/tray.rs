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

    #[cfg(target_os = "windows")]
    pub fn pump_events() -> bool {
        use core::ffi::c_void;

        const PM_REMOVE: u32 = 0x0001;
        const WM_QUIT: u32 = 0x0012;
        const MAX_MESSAGES_PER_TICK: usize = 256;

        #[repr(C)]
        struct Point {
            x: i32,
            y: i32,
        }

        #[repr(C)]
        struct Msg {
            hwnd: *mut c_void,
            message: u32,
            w_param: usize,
            l_param: isize,
            time: u32,
            pt: Point,
        }

        #[link(name = "user32")]
        extern "system" {
            fn PeekMessageW(
                msg: *mut Msg,
                hwnd: *mut c_void,
                msg_filter_min: u32,
                msg_filter_max: u32,
                remove_msg: u32,
            ) -> i32;
            fn TranslateMessage(msg: *const Msg) -> i32;
            fn DispatchMessageW(msg: *const Msg) -> isize;
        }

        let mut msg = Msg {
            hwnd: core::ptr::null_mut(),
            message: 0,
            w_param: 0,
            l_param: 0,
            time: 0,
            pt: Point { x: 0, y: 0 },
        };

        for _ in 0..MAX_MESSAGES_PER_TICK {
            // Safety: `msg` is a valid, properly aligned Win32 `MSG` struct and
            // pumping queued messages for the calling thread is safe here.
            let has_msg = unsafe { PeekMessageW(&mut msg, core::ptr::null_mut(), 0, 0, PM_REMOVE) };
            if has_msg == 0 {
                break;
            }
            if msg.message == WM_QUIT {
                return false;
            }
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        true
    }

    #[cfg(not(target_os = "windows"))]
    pub fn pump_events() -> bool {
        true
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

    pub fn pump_events() -> bool {
        true
    }
}

pub use platform::{create_tray, pump_events, SystemTray};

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
