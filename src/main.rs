fn print_help() {
    println!(
        "flashshot {version}\n\
Minimal one-shot screenshot and annotation tool.\n\
\n\
USAGE:\n\
    flashshot [capture]\n\
    flashshot [OPTIONS]\n\
\n\
OPTIONS:\n\
    -h, --help       Show this help message and exit\n\
    -V, --version    Show version and exit\n\
\n\
SHORTCUTS:\n\
    Enter, Ctrl+C    Copy selection (or full desktop) and exit\n\
    Ctrl+S           Save timestamped PNG to Pictures (or current directory) and exit\n\
    Ctrl+Z           Undo last annotation\n\
    Esc              Cancel and exit",
        version = env!("CARGO_PKG_VERSION")
    );
}

fn main() {
    let mut args = std::env::args().skip(1);
    let first = args.next();
    let has_extra = args.next().is_some();

    match first.as_deref() {
        Some("-h" | "--help") if !has_extra => {
            print_help();
            return;
        }
        Some("-V" | "--version") if !has_extra => {
            println!("flashshot {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        #[cfg(target_os = "linux")]
        Some(arg) if arg == flashshot_platform::SERVE_CLIPBOARD_ARG && !has_extra => {
            if let Err(error) = flashshot_platform::serve_clipboard_from_stdin() {
                eprintln!("Clipboard helper failed: {error}");
                std::process::exit(1);
            }
            return;
        }
        None | Some("capture") if !has_extra => {}
        _ => {
            eprintln!("Usage: flashshot [capture | --help | --version]");
            std::process::exit(2);
        }
    }

    match flashshot_platform::capture_monitors() {
        Ok(monitors) if monitors.is_empty() => {
            eprintln!("No displays were found.");
            std::process::exit(1);
        }
        Ok(monitors) => {
            if let Err(error) = flashshot_ui::launch(monitors) {
                eprintln!("Could not open capture overlay: {error}");
                std::process::exit(1);
            }
        }
        Err(error) => {
            eprintln!("Screen capture failed: {error}");
            std::process::exit(1);
        }
    }
}
