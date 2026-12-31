mod mcp;

use flashshot_core::config::{config_path, load_config, parse_hotkey, save_config};
use flashshot_core::ipc::{start_ipc_server, try_wake_running_instance, IpcCommand, IpcResponse};
use flashshot_core::{
    crop_rgba, encode_png_rgba, format_capture_json, format_monitors_json, parse_region,
    MonitorInfo, PixelRegion, VirtualBounds,
};
use flashshot_platform::autostart::{disable_autostart, enable_autostart};
use flashshot_platform::hotkey::{register_global_hotkey, try_recv_hotkey_press, HotkeyStatus};
use flashshot_platform::{ClipboardBackend, MonitorCapture, SystemClipboard};
use flashshot_ui::tray::{create_tray, pump_events, TrayAction};
use flashshot_ui::{strings, Lang};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct CaptureOptions {
    output: Option<PathBuf>,
    clipboard: bool,
    json: bool,
    stdout: bool,
    print_path: bool,
}

#[derive(Debug, PartialEq)]
enum CliAction {
    Capture,
    OverlayOnce,
    SettingsOnce,
    Tray,
    EnableAutostart,
    DisableAutostart,
    Full(CaptureOptions),
    Delay {
        seconds: f64,
        options: CaptureOptions,
    },
    Region {
        region: PixelRegion,
        options: CaptureOptions,
    },
    ListMonitors {
        json: bool,
    },
    McpStdio,
    Help,
    Version,
    #[cfg(target_os = "linux")]
    ServeClipboard,
}

#[derive(Debug, PartialEq)]
struct ParsedArgs {
    action: CliAction,
    lang: Lang,
    hotkey: Option<String>,
}

fn parse_capture_options<I, S>(iter: &mut I, lang: Lang) -> Result<CaptureOptions, Lang>
where
    I: Iterator<Item = S>,
    S: AsRef<str>,
{
    let mut opts = CaptureOptions::default();
    let mut pending_lang = false;
    let mut _lang_val = lang;

    while let Some(raw) = iter.next() {
        let arg = raw.as_ref();
        if pending_lang {
            _lang_val = Lang::parse(arg).ok_or(lang)?;
            pending_lang = false;
            continue;
        }
        if let Some(path) = arg.strip_prefix("--output=") {
            if path.is_empty() {
                return Err(lang);
            }
            opts.output = Some(PathBuf::from(path));
        } else if arg == "--output" || arg == "-o" {
            let path = iter.next().ok_or(lang)?;
            let path = path.as_ref();
            if path.is_empty() {
                return Err(lang);
            }
            opts.output = Some(PathBuf::from(path));
        } else if arg == "--clipboard" {
            opts.clipboard = true;
        } else if arg == "--json" {
            opts.json = true;
        } else if arg == "--stdout" {
            opts.stdout = true;
        } else if arg == "--print-path" {
            opts.print_path = true;
        } else if let Some(value) = arg.strip_prefix("--lang=") {
            _lang_val = Lang::parse(value).ok_or(lang)?;
        } else if arg == "--lang" {
            pending_lang = true;
        } else {
            return Err(lang);
        }
    }

    if pending_lang {
        return Err(lang);
    }

    Ok(opts)
}

fn parse_args<I, S>(args: I, default_lang: Lang) -> Result<ParsedArgs, Lang>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut lang = default_lang;
    let mut action: Option<CliAction> = None;
    let mut hotkey: Option<String> = None;
    let mut iter = args.into_iter();

    while let Some(raw) = iter.next() {
        let arg = raw.as_ref();
        if let Some(value) = arg.strip_prefix("--lang=") {
            lang = Lang::parse(value).ok_or(lang)?;
        } else if arg == "--lang" {
            let value = iter.next().ok_or(lang)?;
            lang = Lang::parse(value.as_ref()).ok_or(lang)?;
        } else if let Some(value) = arg.strip_prefix("--hotkey=") {
            if value.is_empty() {
                return Err(lang);
            }
            hotkey = Some(value.to_string());
        } else if arg == "--hotkey" {
            let value = iter.next().ok_or(lang)?;
            if value.as_ref().is_empty() {
                return Err(lang);
            }
            hotkey = Some(value.as_ref().to_string());
        } else if arg == "-h" || arg == "--help" {
            if action.is_some() {
                return Err(lang);
            }
            action = Some(CliAction::Help);
        } else if arg == "-V" || arg == "--version" {
            if action.is_some() {
                return Err(lang);
            }
            action = Some(CliAction::Version);
        } else if arg == "capture" {
            if action.is_some() {
                return Err(lang);
            }
            action = Some(CliAction::Capture);
        } else if arg == "tray" || arg == "--tray" || arg == "--daemon" {
            if action.is_some() {
                return Err(lang);
            }
            action = Some(CliAction::Tray);
        } else if arg == "--overlay-once" {
            if action.is_some() {
                return Err(lang);
            }
            action = Some(CliAction::OverlayOnce);
        } else if arg == "--settings-once" {
            if action.is_some() {
                return Err(lang);
            }
            action = Some(CliAction::SettingsOnce);
        } else if arg == "--enable-autostart" {
            if action.is_some() {
                return Err(lang);
            }
            action = Some(CliAction::EnableAutostart);
        } else if arg == "--disable-autostart" {
            if action.is_some() {
                return Err(lang);
            }
            action = Some(CliAction::DisableAutostart);
        } else if arg == "full" {
            if action.is_some() {
                return Err(lang);
            }
            let options = parse_capture_options(&mut iter, lang)?;
            action = Some(CliAction::Full(options));
        } else if arg == "delay" {
            if action.is_some() {
                return Err(lang);
            }
            let raw_secs = iter.next().ok_or(lang)?;
            let seconds = raw_secs.as_ref().parse::<f64>().map_err(|_| lang)?;
            if !seconds.is_finite() || seconds < 0.0 {
                return Err(lang);
            }
            let options = parse_capture_options(&mut iter, lang)?;
            action = Some(CliAction::Delay { seconds, options });
        } else if arg == "region" {
            if action.is_some() {
                return Err(lang);
            }
            let raw_region = iter.next().ok_or(lang)?;
            let region = parse_region(raw_region.as_ref()).map_err(|_| lang)?;
            let options = parse_capture_options(&mut iter, lang)?;
            action = Some(CliAction::Region { region, options });
        } else if arg == "list-monitors" {
            if action.is_some() {
                return Err(lang);
            }
            let mut json = false;
            while let Some(flag_raw) = iter.next() {
                let flag = flag_raw.as_ref();
                if flag == "--json" {
                    json = true;
                } else if let Some(value) = flag.strip_prefix("--lang=") {
                    lang = Lang::parse(value).ok_or(lang)?;
                } else if flag == "--lang" {
                    let value = iter.next().ok_or(lang)?;
                    lang = Lang::parse(value.as_ref()).ok_or(lang)?;
                } else {
                    return Err(lang);
                }
            }
            action = Some(CliAction::ListMonitors { json });
        } else if arg == "mcp-stdio" {
            if action.is_some() {
                return Err(lang);
            }
            action = Some(CliAction::McpStdio);
        } else {
            #[cfg(target_os = "linux")]
            if arg == flashshot_platform::SERVE_CLIPBOARD_ARG {
                if action.is_some() {
                    return Err(lang);
                }
                action = Some(CliAction::ServeClipboard);
                continue;
            }
            return Err(lang);
        }
    }

    Ok(ParsedArgs {
        action: action.unwrap_or(CliAction::Capture),
        lang,
        hotkey,
    })
}

fn default_output_path() -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let filename = format!("flashshot-{stamp}.png");

    let candidate_dir = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .map(|home| home.join("Pictures"))
        .filter(|dir| dir.is_dir())
        .or_else(|| {
            let temp = std::env::temp_dir();
            temp.is_dir().then_some(temp)
        });

    match candidate_dir {
        Some(dir) => dir.join(filename),
        None => PathBuf::from(filename),
    }
}

fn absolute_path_string(path: &Path) -> String {
    if let Ok(canonical) = std::fs::canonicalize(path) {
        return canonical.to_string_lossy().into_owned();
    }
    if path.is_absolute() {
        path.to_string_lossy().into_owned()
    } else if let Ok(cwd) = std::env::current_dir() {
        cwd.join(path).to_string_lossy().into_owned()
    } else {
        path.to_string_lossy().into_owned()
    }
}

fn stitch_monitors_rgba(monitors: &[MonitorCapture]) -> Result<(u32, u32, Vec<u8>, f32), String> {
    if monitors.is_empty() {
        return Err("no displays were found".into());
    }
    if monitors.len() == 1 {
        let m = &monitors[0];
        let scale = m.info.normalized_scale_factor();
        return Ok((
            m.image.width(),
            m.image.height(),
            m.image.as_raw().clone(),
            scale,
        ));
    }

    let infos: Vec<MonitorInfo> = monitors.iter().map(|m| m.info.clone()).collect();
    let bounds = VirtualBounds::from_monitors(&infos)
        .ok_or_else(|| "could not compute virtual desktop bounds".to_string())?;
    let (canvas_w, canvas_h) = bounds.canvas_size();
    let mut canvas = vec![0u8; (canvas_w as usize) * (canvas_h as usize) * 4];

    for monitor in monitors {
        let dest = bounds.monitor_canvas_rect(&monitor.info);
        let dst_x0 = dest.x.max(0.0) as u32;
        let dst_y0 = dest.y.max(0.0) as u32;
        let dst_w = (dest.width.round().max(1.0) as u32).min(canvas_w.saturating_sub(dst_x0));
        let dst_h = (dest.height.round().max(1.0) as u32).min(canvas_h.saturating_sub(dst_y0));
        let src_w = monitor.image.width();
        let src_h = monitor.image.height();
        let src = monitor.image.as_raw();

        if dst_w == src_w && dst_h == src_h {
            let row_bytes = (src_w as usize) * 4;
            for row in 0..src_h as usize {
                let s_start = row * row_bytes;
                let d_start =
                    (((dst_y0 as usize) + row) * (canvas_w as usize) + dst_x0 as usize) * 4;
                canvas[d_start..d_start + row_bytes]
                    .copy_from_slice(&src[s_start..s_start + row_bytes]);
            }
        } else {
            for dy in 0..dst_h {
                let sy = ((dy as u64 * src_h as u64) / dst_h.max(1) as u64)
                    .min(src_h.saturating_sub(1) as u64) as usize;
                for dx in 0..dst_w {
                    let sx = ((dx as u64 * src_w as u64) / dst_w.max(1) as u64)
                        .min(src_w.saturating_sub(1) as u64) as usize;
                    let s_idx = (sy * src_w as usize + sx) * 4;
                    let d_idx = (((dst_y0 + dy) as usize) * (canvas_w as usize)
                        + (dst_x0 + dx) as usize)
                        * 4;
                    canvas[d_idx..d_idx + 4].copy_from_slice(&src[s_idx..s_idx + 4]);
                }
            }
        }
    }

    Ok((canvas_w, canvas_h, canvas, bounds.max_scale))
}

fn execute_capture(
    region: Option<PixelRegion>,
    options: &CaptureOptions,
) -> Result<(Option<String>, u32, u32, f32, bool), String> {
    let monitors = flashshot_platform::capture_monitors()?;
    if monitors.is_empty() {
        return Err("no displays were found".into());
    }

    let (full_w, full_h, full_rgba, scale) = stitch_monitors_rgba(&monitors)?;
    let (width, height, rgba) = match region {
        Some(r) => crop_rgba(full_w, full_h, &full_rgba, r)?,
        None => (full_w, full_h, full_rgba),
    };

    let mut copied = false;
    if options.clipboard {
        if region.is_none() && monitors.len() == 1 {
            let mut clipboard = SystemClipboard;
            clipboard.copy_image(&monitors[0].image)?;
            copied = true;
        } else {
            return Err(
                "direct --clipboard is currently supported for single-monitor full captures".into(),
            );
        }
    }

    let should_save = options.output.is_some()
        || options.print_path
        || (options.json && !options.stdout && !options.clipboard)
        || (!options.stdout && !options.clipboard && !options.json);

    let saved_path = if should_save {
        let target = options.output.clone().unwrap_or_else(default_output_path);
        if let Some(parent) = target.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
            }
        }
        let png = encode_png_rgba(width, height, &rgba)?;
        std::fs::write(&target, png).map_err(|error| error.to_string())?;
        Some(absolute_path_string(&target))
    } else {
        None
    };

    if options.stdout {
        let png = encode_png_rgba(width, height, &rgba)?;
        let stdout = std::io::stdout();
        let mut handle = stdout.lock();
        handle.write_all(&png).map_err(|error| error.to_string())?;
        handle.flush().map_err(|error| error.to_string())?;
    }

    Ok((saved_path, width, height, scale, copied))
}

fn emit_capture_result(
    options: &CaptureOptions,
    saved_path: Option<&str>,
    width: u32,
    height: u32,
    scale: f32,
    copied: bool,
) {
    if options.stdout {
        return;
    }
    if options.json {
        println!(
            "{}",
            format_capture_json(saved_path, width, height, scale, copied)
        );
    } else if options.print_path {
        if let Some(path) = saved_path {
            println!("{path}");
        }
    } else if let Some(path) = saved_path {
        println!("{path}");
    }
}

fn print_help(lang: Lang) {
    let s = strings(lang);
    println!(
        "flashshot {}\n{}\n\nAutomation CLI:\n  flashshot full [--output <path>] [--clipboard] [--json] [--stdout] [--print-path]\n  flashshot delay <seconds> [--output <path>] [--clipboard] [--json] [--stdout] [--print-path]\n  flashshot region <x,y,w,h> [--output <path>] [--clipboard] [--json] [--stdout] [--print-path]\n  flashshot list-monitors [--json]\n  flashshot mcp-stdio    Line-delimited JSON-RPC 2.0 automation interface over stdio",
        env!("CARGO_PKG_VERSION"),
        s.cli_help_body
    );
}

fn run_mcp_stdio() -> Result<(), String> {
    mcp::run_stdio(|request| match request {
        mcp::ToolRequest::ListMonitors => {
            let monitors = flashshot_platform::capture_monitors()?;
            let infos: Vec<MonitorInfo> = monitors.into_iter().map(|m| m.info).collect();
            Ok(format_monitors_json(&infos))
        }
        mcp::ToolRequest::CaptureFull { output, clipboard } => {
            let options = CaptureOptions {
                output: output.map(PathBuf::from),
                clipboard,
                json: true,
                stdout: false,
                print_path: false,
            };
            let (path, width, height, scale, copied) = execute_capture(None, &options)?;
            Ok(format_capture_json(
                path.as_deref(),
                width,
                height,
                scale,
                copied,
            ))
        }
        mcp::ToolRequest::CaptureRegion {
            region,
            output,
            clipboard,
        } => {
            let options = CaptureOptions {
                output: output.map(PathBuf::from),
                clipboard,
                json: true,
                stdout: false,
                print_path: false,
            };
            let (path, width, height, scale, copied) = execute_capture(Some(region), &options)?;
            Ok(format_capture_json(
                path.as_deref(),
                width,
                height,
                scale,
                copied,
            ))
        }
    })
}

fn main() {
    let default_lang = Lang::detect();
    let parsed = match parse_args(std::env::args().skip(1), default_lang) {
        Ok(parsed) => parsed,
        Err(lang) => {
            eprintln!("{}", strings(lang).cli_usage);
            std::process::exit(2);
        }
    };
    let s = strings(parsed.lang);

    match parsed.action {
        CliAction::Help => {
            print_help(parsed.lang);
            return;
        }
        CliAction::Version => {
            println!("flashshot {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        #[cfg(target_os = "linux")]
        CliAction::ServeClipboard => {
            if let Err(error) = flashshot_platform::serve_clipboard_from_stdin() {
                eprintln!("{}: {error}", s.cli_clipboard_helper_failed);
                std::process::exit(1);
            }
            return;
        }
        CliAction::ListMonitors { json } => match flashshot_platform::capture_monitors() {
            Ok(monitors) => {
                let infos: Vec<MonitorInfo> = monitors.into_iter().map(|m| m.info).collect();
                if json {
                    println!("{}", format_monitors_json(&infos));
                } else {
                    for m in infos {
                        let (lw, lh) = m.logical_size();
                        println!(
                            "{}: {}x{} ({:.0}x{:.0} logical) @ ({}, {}) scale={}",
                            m.id,
                            m.pixel_width,
                            m.pixel_height,
                            lw,
                            lh,
                            m.x,
                            m.y,
                            m.normalized_scale_factor()
                        );
                    }
                }
                return;
            }
            Err(error) => {
                eprintln!("{}: {error}", s.cli_capture_failed);
                std::process::exit(1);
            }
        },
        CliAction::Full(options) => match execute_capture(None, &options) {
            Ok((path, w, h, scale, copied)) => {
                emit_capture_result(&options, path.as_deref(), w, h, scale, copied);
                return;
            }
            Err(error) => {
                eprintln!("{}: {error}", s.cli_capture_failed);
                std::process::exit(1);
            }
        },
        CliAction::Delay { seconds, options } => {
            if seconds > 0.0 {
                std::thread::sleep(Duration::from_secs_f64(seconds));
            }
            match execute_capture(None, &options) {
                Ok((path, w, h, scale, copied)) => {
                    emit_capture_result(&options, path.as_deref(), w, h, scale, copied);
                    return;
                }
                Err(error) => {
                    eprintln!("{}: {error}", s.cli_capture_failed);
                    std::process::exit(1);
                }
            }
        }
        CliAction::Region { region, options } => match execute_capture(Some(region), &options) {
            Ok((path, w, h, scale, copied)) => {
                emit_capture_result(&options, path.as_deref(), w, h, scale, copied);
                return;
            }
            Err(error) => {
                eprintln!("{}: {error}", s.cli_capture_failed);
                std::process::exit(1);
            }
        },
        CliAction::McpStdio => {
            if let Err(error) = run_mcp_stdio() {
                eprintln!("{error}");
                std::process::exit(1);
            }
            return;
        }
        CliAction::EnableAutostart => {
            match std::env::current_exe()
                .map_err(|e| e.to_string())
                .and_then(|exe| enable_autostart(&exe))
            {
                Ok(path) => {
                    println!("Autostart enabled: {}", path.display());
                    return;
                }
                Err(error) => {
                    eprintln!("Could not enable autostart: {error}");
                    std::process::exit(1);
                }
            }
        }
        CliAction::DisableAutostart => match disable_autostart() {
            Ok(removed) => {
                if removed {
                    println!("Autostart disabled.");
                } else {
                    println!("Autostart was not enabled.");
                }
                return;
            }
            Err(error) => {
                eprintln!("Could not disable autostart: {error}");
                std::process::exit(1);
            }
        },
        CliAction::SettingsOnce => {
            run_settings_once(parsed.lang);
            return;
        }
        CliAction::Tray => {
            run_tray_mode(parsed.lang, parsed.hotkey);
            return;
        }
        CliAction::OverlayOnce => {}
        CliAction::Capture => {
            if try_wake_running_instance(IpcCommand::Capture) {
                return;
            }
        }
    }

    match flashshot_platform::capture_monitors() {
        Ok(monitors) if monitors.is_empty() => {
            eprintln!("{}", s.cli_no_displays);
            std::process::exit(1);
        }
        Ok(monitors) => {
            if let Err(error) = flashshot_ui::launch_with_lang(monitors, parsed.lang) {
                eprintln!("{}: {error}", s.cli_overlay_failed);
                std::process::exit(1);
            }
        }
        Err(error) => {
            eprintln!("{}: {error}", s.cli_capture_failed);
            std::process::exit(1);
        }
    }
}

fn spawn_self(args: &[&str]) {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
}

fn wayland_hotkey_note(lang: Lang) -> Option<String> {
    let is_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
    if !is_wayland {
        return None;
    }
    Some(strings(lang).settings_wayland_hint.to_string())
}

fn run_settings_once(lang: Lang) {
    let mut cfg = load_config();
    let cfg_path = config_path().to_string_lossy().into_owned();
    let note = wayland_hotkey_note(lang);
    if let Ok(Some(new_hotkey)) =
        flashshot_ui::launch_settings(lang, cfg.hotkey.clone(), cfg_path, note)
    {
        if let Ok(parsed) = parse_hotkey(&new_hotkey) {
            cfg.hotkey = parsed.to_string();
            let _ = save_config(&cfg);
        }
    }
}

fn run_tray_mode(lang: Lang, hotkey_override: Option<String>) {
    if try_wake_running_instance(IpcCommand::Ping) {
        return;
    }

    let mut cfg = load_config();
    if let Some(raw_hotkey) = hotkey_override {
        match parse_hotkey(&raw_hotkey) {
            Ok(parsed) => {
                cfg.hotkey = parsed.to_string();
                let _ = save_config(&cfg);
            }
            Err(error) => {
                eprintln!("Invalid hotkey '{raw_hotkey}': {error}");
                std::process::exit(2);
            }
        }
    }

    let (ipc_tx, ipc_rx) = std::sync::mpsc::channel::<IpcCommand>();
    let _ipc_server = match start_ipc_server(move |cmd| {
        let reply = match cmd {
            IpcCommand::Ping => IpcResponse::Pong,
            _ => IpcResponse::Ok,
        };
        let _ = ipc_tx.send(cmd);
        reply
    }) {
        Ok(server) => server,
        Err(error) => {
            eprintln!("Could not start local IPC server: {error}");
            std::process::exit(1);
        }
    };

    let (hotkey_guard, hotkey_status) = register_global_hotkey(&cfg.hotkey);
    match hotkey_status {
        HotkeyStatus::Registered(combo) => {
            eprintln!("Global hotkey registered: {combo}");
        }
        HotkeyStatus::DelegatedToCompositor(note) => {
            eprintln!("{note}");
        }
        HotkeyStatus::Unavailable(reason) => {
            eprintln!("Global hotkey unavailable: {reason}");
        }
    }

    let tray = match create_tray(lang) {
        Ok(tray) => tray,
        Err(error) => {
            eprintln!("Could not initialize system tray: {error}");
            std::process::exit(1);
        }
    };

    let lang_code = lang.code();
    let poll_interval = if cfg!(target_os = "windows") {
        Duration::from_millis(15)
    } else {
        Duration::from_millis(50)
    };
    loop {
        if !pump_events() {
            return;
        }

        while let Some(action) = tray.try_recv_action() {
            match action {
                TrayAction::NewCapture => spawn_self(&["--overlay-once", "--lang", lang_code]),
                TrayAction::FullScreen => spawn_self(&["full", "--clipboard"]),
                TrayAction::OpenSettings => spawn_self(&["--settings-once", "--lang", lang_code]),
                TrayAction::Quit => return,
            }
        }

        while let Ok(cmd) = ipc_rx.try_recv() {
            match cmd {
                IpcCommand::Capture => spawn_self(&["--overlay-once", "--lang", lang_code]),
                IpcCommand::Full => spawn_self(&["full", "--clipboard"]),
                IpcCommand::Quit => return,
                IpcCommand::Ping => {}
            }
        }

        if let Some(ref guard) = hotkey_guard {
            if try_recv_hotkey_press(guard) {
                spawn_self(&["--overlay-once", "--lang", lang_code]);
            }
        }

        std::thread::sleep(poll_interval);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_default_capture_and_lang_flags() {
        assert_eq!(
            parse_args::<[&str; 0], _>([], Lang::En),
            Ok(ParsedArgs {
                action: CliAction::Capture,
                lang: Lang::En,
                hotkey: None,
            })
        );
        assert_eq!(
            parse_args(["capture", "--lang", "es"], Lang::En),
            Ok(ParsedArgs {
                action: CliAction::Capture,
                lang: Lang::Es,
                hotkey: None,
            })
        );
        assert_eq!(
            parse_args(["--lang=es", "--help"], Lang::En),
            Ok(ParsedArgs {
                action: CliAction::Help,
                lang: Lang::Es,
                hotkey: None,
            })
        );
        assert_eq!(
            parse_args(["--version"], Lang::Es),
            Ok(ParsedArgs {
                action: CliAction::Version,
                lang: Lang::Es,
                hotkey: None,
            })
        );
    }

    #[test]
    fn parses_tray_hotkey_and_autostart_flags() {
        assert_eq!(
            parse_args(["tray", "--hotkey", "Ctrl+Shift+S"], Lang::En),
            Ok(ParsedArgs {
                action: CliAction::Tray,
                lang: Lang::En,
                hotkey: Some("Ctrl+Shift+S".into()),
            })
        );
        assert_eq!(
            parse_args(["--tray", "--hotkey=PrintScreen"], Lang::Es),
            Ok(ParsedArgs {
                action: CliAction::Tray,
                lang: Lang::Es,
                hotkey: Some("PrintScreen".into()),
            })
        );
        assert_eq!(
            parse_args(["--daemon"], Lang::En),
            Ok(ParsedArgs {
                action: CliAction::Tray,
                lang: Lang::En,
                hotkey: None,
            })
        );
        assert_eq!(
            parse_args(["--enable-autostart"], Lang::En),
            Ok(ParsedArgs {
                action: CliAction::EnableAutostart,
                lang: Lang::En,
                hotkey: None,
            })
        );
        assert_eq!(
            parse_args(["--disable-autostart"], Lang::En),
            Ok(ParsedArgs {
                action: CliAction::DisableAutostart,
                lang: Lang::En,
                hotkey: None,
            })
        );
        assert_eq!(
            parse_args(["--overlay-once", "--lang", "es"], Lang::En),
            Ok(ParsedArgs {
                action: CliAction::OverlayOnce,
                lang: Lang::Es,
                hotkey: None,
            })
        );
    }

    #[test]
    fn parses_zero_ui_capture_modes_and_flags() {
        assert_eq!(
            parse_args(
                ["full", "--output", "out.png", "--clipboard", "--json"],
                Lang::En
            ),
            Ok(ParsedArgs {
                action: CliAction::Full(CaptureOptions {
                    output: Some(PathBuf::from("out.png")),
                    clipboard: true,
                    json: true,
                    stdout: false,
                    print_path: false,
                }),
                lang: Lang::En,
                hotkey: None,
            })
        );
        assert_eq!(
            parse_args(["delay", "2.5", "--stdout"], Lang::En),
            Ok(ParsedArgs {
                action: CliAction::Delay {
                    seconds: 2.5,
                    options: CaptureOptions {
                        stdout: true,
                        ..CaptureOptions::default()
                    },
                },
                lang: Lang::En,
                hotkey: None,
            })
        );
        assert_eq!(
            parse_args(["region", "10,20,300,200", "--print-path"], Lang::En),
            Ok(ParsedArgs {
                action: CliAction::Region {
                    region: PixelRegion {
                        x: 10,
                        y: 20,
                        width: 300,
                        height: 200,
                    },
                    options: CaptureOptions {
                        print_path: true,
                        ..CaptureOptions::default()
                    },
                },
                lang: Lang::En,
                hotkey: None,
            })
        );
        assert_eq!(
            parse_args(["list-monitors", "--json"], Lang::En),
            Ok(ParsedArgs {
                action: CliAction::ListMonitors { json: true },
                lang: Lang::En,
                hotkey: None,
            })
        );
        assert_eq!(
            parse_args(["mcp-stdio"], Lang::En),
            Ok(ParsedArgs {
                action: CliAction::McpStdio,
                lang: Lang::En,
                hotkey: None,
            })
        );
    }

    #[test]
    fn rejects_invalid_lang_and_unknown_args() {
        assert!(parse_args(["--lang", "fr"], Lang::En).is_err());
        assert!(parse_args(["--lang"], Lang::En).is_err());
        assert!(parse_args(["--hotkey"], Lang::En).is_err());
        assert!(parse_args(["--hotkey="], Lang::En).is_err());
        assert!(parse_args(["--unknown"], Lang::En).is_err());
        assert!(parse_args(["capture", "--help"], Lang::En).is_err());
        assert!(parse_args(["delay", "-1"], Lang::En).is_err());
        assert!(parse_args(["delay", "abc"], Lang::En).is_err());
        assert!(parse_args(["region", "0,0,0,10"], Lang::En).is_err());
    }
}
