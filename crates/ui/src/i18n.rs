#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lang {
    #[default]
    En,
    Es,
}

impl Lang {
    pub fn detect() -> Self {
        for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
            if let Ok(value) = std::env::var(var) {
                let trimmed = value.trim();
                if !trimmed.is_empty() {
                    return Self::from_locale(trimmed);
                }
            }
        }
        Self::En
    }

    pub fn from_locale(locale: &str) -> Self {
        if locale.trim().to_ascii_lowercase().starts_with("es") {
            Self::Es
        } else {
            Self::En
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "en" => Some(Self::En),
            "es" => Some(Self::Es),
            _ => None,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::En => "EN",
            Self::Es => "ES",
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::En => Self::Es,
            Self::Es => Self::En,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Strings {
    pub tool_select: &'static str,
    pub tool_arrow: &'static str,
    pub tool_rect: &'static str,
    pub tool_ellipse: &'static str,
    pub tool_text: &'static str,
    pub tool_pen: &'static str,
    pub tool_highlighter: &'static str,
    pub tool_step: &'static str,
    pub tool_pixelate: &'static str,
    pub tool_blur: &'static str,
    pub tool_censor: &'static str,
    pub text_hint: &'static str,
    pub default_text: &'static str,
    pub size_label: &'static str,
    pub size_tooltip_stroke: &'static str,
    pub size_tooltip_pixel: &'static str,
    pub size_tooltip_blur: &'static str,
    pub undo: &'static str,
    pub undo_tooltip: &'static str,
    pub redo: &'static str,
    pub redo_tooltip: &'static str,
    pub pin: &'static str,
    pub pin_tooltip: &'static str,
    pub copy_path: &'static str,
    pub copy_path_tooltip: &'static str,
    pub lang_tooltip: &'static str,
    pub copy: &'static str,
    pub copy_tooltip: &'static str,
    pub save: &'static str,
    pub save_tooltip: &'static str,
    pub cancel: &'static str,
    pub cancel_tooltip: &'static str,
    pub status_copied: &'static str,
    pub status_copy_failed: &'static str,
    pub status_saved: &'static str,
    pub status_save_failed: &'static str,
    pub status_copied_color: &'static str,
    pub status_copied_path: &'static str,
    pub status_copy_text_failed: &'static str,
    pub pinned_hint: &'static str,
    pub tray_new_capture: &'static str,
    pub tray_full_screen: &'static str,
    pub tray_settings: &'static str,
    pub tray_quit: &'static str,
    pub tray_tooltip: &'static str,
    pub settings_title: &'static str,
    pub settings_hotkey_label: &'static str,
    pub settings_config_path_label: &'static str,
    pub settings_wayland_hint: &'static str,
    pub settings_save: &'static str,
    pub settings_close: &'static str,
    pub cli_usage: &'static str,
    pub cli_no_displays: &'static str,
    pub cli_overlay_failed: &'static str,
    pub cli_capture_failed: &'static str,
    pub cli_clipboard_helper_failed: &'static str,
    pub cli_help_body: &'static str,
    pub eyedropper_tooltip: &'static str,
    pub color_picker_tooltip: &'static str,
    pub drag_toolbar_tooltip: &'static str,
    pub thickness_small_tooltip: &'static str,
    pub thickness_medium_tooltip: &'static str,
    pub thickness_large_tooltip: &'static str,
}

pub fn strings(lang: Lang) -> Strings {
    match lang {
        Lang::En => Strings {
            tool_select: "Select",
            tool_arrow: "Arrow",
            tool_rect: "Rect",
            tool_ellipse: "Ellipse",
            tool_text: "Text",
            tool_pen: "Pen",
            tool_highlighter: "Highlight",
            tool_step: "Step",
            tool_pixelate: "Pixel",
            tool_blur: "Blur",
            tool_censor: "Censor",
            text_hint: "Label",
            default_text: "Text",
            size_label: "Size",
            size_tooltip_stroke: "Stroke width / step size",
            size_tooltip_pixel: "Pixelate block size",
            size_tooltip_blur: "Blur radius",
            undo: "Undo",
            undo_tooltip: "Undo (Ctrl+Z)",
            redo: "Redo",
            redo_tooltip: "Redo (Ctrl+Y / Ctrl+Shift+Z)",
            pin: "Pin",
            pin_tooltip: "Pin selection to screen (P)",
            copy_path: "Path",
            copy_path_tooltip: "Save PNG & copy path (Ctrl+Shift+C)",
            lang_tooltip: "Switch language (EN / ES)",
            copy: "Copy",
            copy_tooltip: "Enter / Ctrl+C",
            save: "Save",
            save_tooltip: "Ctrl+S",
            cancel: "Esc",
            cancel_tooltip: "Cancel",
            status_copied: "Copied selection",
            status_copy_failed: "Copy failed",
            status_saved: "Saved",
            status_save_failed: "Save failed",
            status_copied_color: "Copied",
            status_copied_path: "Saved & copied path",
            status_copy_text_failed: "Could not copy text",
            pinned_hint: "Drag to move · Esc to close",
            tray_new_capture: "New capture",
            tray_full_screen: "Full screen",
            tray_settings: "Hotkey / Settings",
            tray_quit: "Quit",
            tray_tooltip: "Flashshot",
            settings_title: "Flashshot Settings",
            settings_hotkey_label: "Global hotkey:",
            settings_config_path_label: "Config file:",
            settings_wayland_hint:
                "On Wayland, bind your shortcut in the compositor to `flashshot capture`.",
            settings_save: "Save",
            settings_close: "Close",
            cli_usage: "Usage: flashshot [capture | --lang es|en | --help | --version]",
            cli_no_displays: "No displays were found.",
            cli_overlay_failed: "Could not open capture overlay",
            cli_capture_failed: "Screen capture failed",
            cli_clipboard_helper_failed: "Clipboard helper failed",
            cli_help_body: "\
Minimal one-shot screenshot and annotation tool.

USAGE:
    flashshot [capture] [--lang es|en]
    flashshot [OPTIONS]

OPTIONS:
    --lang <es|en>           Set UI language (auto-detected from system locale)
    -h, --help               Show this help message and exit
    -V, --version            Show version and exit

SHORTCUTS:
    Enter, Ctrl+C            Copy selection (or full desktop) and exit
    Ctrl+S                   Save timestamped PNG to Pictures (or current directory) and exit
    Ctrl+Shift+C             Save timestamped PNG and copy file path
    H, Shift+C               Copy hovered pixel #HEX color
    P                        Pin selection to a borderless always-on-top window
    Ctrl+Z                   Undo last annotation
    Ctrl+Y, Ctrl+Shift+Z     Redo undone annotation
    Esc                      Cancel and exit",
            eyedropper_tooltip: "Color loupe / copy #HEX (H / Shift+C)",
            color_picker_tooltip: "Color palette & RGBA picker",
            drag_toolbar_tooltip: "Drag toolbar",
            thickness_small_tooltip: "Thin (S)",
            thickness_medium_tooltip: "Medium (M)",
            thickness_large_tooltip: "Thick (L)",
        },
        Lang::Es => Strings {
            tool_select: "Sel",
            tool_arrow: "Flecha",
            tool_rect: "Rect",
            tool_ellipse: "Elipse",
            tool_text: "Texto",
            tool_pen: "Lapiz",
            tool_highlighter: "Resaltar",
            tool_step: "Paso",
            tool_pixelate: "Pixelar",
            tool_blur: "Blur",
            tool_censor: "Censurar",
            text_hint: "Etiqueta",
            default_text: "Texto",
            size_label: "Tam",
            size_tooltip_stroke: "Grosor de trazo / paso",
            size_tooltip_pixel: "Tamano de bloque pixelado",
            size_tooltip_blur: "Radio de desenfoque",
            undo: "Deshacer",
            undo_tooltip: "Deshacer (Ctrl+Z)",
            redo: "Rehacer",
            redo_tooltip: "Rehacer (Ctrl+Y / Ctrl+Shift+Z)",
            pin: "Fijar",
            pin_tooltip: "Fijar seleccion en pantalla (P)",
            copy_path: "Ruta",
            copy_path_tooltip: "Guardar PNG y copiar ruta (Ctrl+Shift+C)",
            lang_tooltip: "Cambiar idioma (ES / EN)",
            copy: "Copiar",
            copy_tooltip: "Enter / Ctrl+C",
            save: "Guardar",
            save_tooltip: "Ctrl+S",
            cancel: "Esc",
            cancel_tooltip: "Cancelar",
            status_copied: "Seleccion copiada",
            status_copy_failed: "Error al copiar",
            status_saved: "Guardado",
            status_save_failed: "Error al guardar",
            status_copied_color: "Copiado",
            status_copied_path: "Guardado y ruta copiada",
            status_copy_text_failed: "No se pudo copiar texto",
            pinned_hint: "Arrastra para mover · Esc para cerrar",
            tray_new_capture: "Nueva captura",
            tray_full_screen: "Pantalla completa",
            tray_settings: "Atajo / Configuración",
            tray_quit: "Salir",
            tray_tooltip: "Flashshot",
            settings_title: "Configuración de Flashshot",
            settings_hotkey_label: "Atajo global:",
            settings_config_path_label: "Archivo de configuración:",
            settings_wayland_hint:
                "En Wayland, vincula tu atajo en el compositor a `flashshot capture`.",
            settings_save: "Guardar",
            settings_close: "Cerrar",
            cli_usage: "Uso: flashshot [capture | --lang es|en | --help | --version]",
            cli_no_displays: "No se encontraron pantallas.",
            cli_overlay_failed: "No se pudo abrir la interfaz de captura",
            cli_capture_failed: "Error en la captura de pantalla",
            cli_clipboard_helper_failed: "Error en el helper de portapapeles",
            cli_help_body: "\
Herramienta minimalista de captura y anotacion en un solo paso.

USO:
    flashshot [capture] [--lang es|en]
    flashshot [OPCIONES]

OPCIONES:
    --lang <es|en>           Idioma de la interfaz (detectado del sistema por defecto)
    -h, --help               Muestra esta ayuda y sale
    -V, --version            Muestra la version y sale

ATAJOS:
    Enter, Ctrl+C            Copia la seleccion (o todo el escritorio) y sale
    Ctrl+S                   Guarda un PNG con marca de tiempo en Imagenes y sale
    Ctrl+Shift+C             Guarda un PNG con marca de tiempo y copia su ruta
    H, Shift+C               Copia el color #HEX del pixel bajo el cursor
    P                        Fija la seleccion en una ventana sin bordes siempre visible
    Ctrl+Z                   Deshace la ultima anotacion
    Ctrl+Y, Ctrl+Shift+Z     Rehace la anotacion deshecha
    Esc                      Cancela y sale",
            eyedropper_tooltip: "Lupa de color / copiar #HEX (H / Shift+C)",
            color_picker_tooltip: "Paleta de color y selector RGBA",
            drag_toolbar_tooltip: "Arrastrar barra",
            thickness_small_tooltip: "Fino (S)",
            thickness_medium_tooltip: "Medio (M)",
            thickness_large_tooltip: "Grueso (L)",
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_spanish_and_english_locales() {
        assert_eq!(Lang::from_locale("es_PE.UTF-8"), Lang::Es);
        assert_eq!(Lang::from_locale("ES-ES"), Lang::Es);
        assert_eq!(Lang::from_locale("es"), Lang::Es);
        assert_eq!(Lang::from_locale("en_US.UTF-8"), Lang::En);
        assert_eq!(Lang::from_locale("fr_FR.UTF-8"), Lang::En);
        assert_eq!(Lang::from_locale(""), Lang::En);
    }

    #[test]
    fn parses_cli_lang_values_case_insensitively() {
        assert_eq!(Lang::parse("es"), Some(Lang::Es));
        assert_eq!(Lang::parse("ES"), Some(Lang::Es));
        assert_eq!(Lang::parse("en"), Some(Lang::En));
        assert_eq!(Lang::parse(" En "), Some(Lang::En));
        assert_eq!(Lang::parse("pt"), None);
        assert_eq!(Lang::parse(""), None);
    }

    #[test]
    fn toggles_between_en_and_es() {
        assert_eq!(Lang::En.toggle(), Lang::Es);
        assert_eq!(Lang::Es.toggle(), Lang::En);
        assert_eq!(Lang::En.code(), "EN");
        assert_eq!(Lang::Es.code(), "ES");
    }
}
