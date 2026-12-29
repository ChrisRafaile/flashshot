fn main() {
    let command = std::env::args().nth(1);
    if command.as_deref().is_some_and(|arg| arg != "capture") {
        eprintln!("Usage: flashshot [capture]");
        std::process::exit(2);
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
