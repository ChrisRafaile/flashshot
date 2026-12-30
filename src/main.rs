use flashshot_ui::{strings, Lang};

#[derive(Debug, PartialEq, Eq)]
enum CliAction {
    Capture,
    Help,
    Version,
    #[cfg(target_os = "linux")]
    ServeClipboard,
}

#[derive(Debug, PartialEq, Eq)]
struct ParsedArgs {
    action: CliAction,
    lang: Lang,
}

fn parse_args<I, S>(args: I, default_lang: Lang) -> Result<ParsedArgs, Lang>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut lang = default_lang;
    let mut action: Option<CliAction> = None;
    let mut iter = args.into_iter();

    while let Some(raw) = iter.next() {
        let arg = raw.as_ref();
        if let Some(value) = arg.strip_prefix("--lang=") {
            lang = Lang::parse(value).ok_or(lang)?;
        } else if arg == "--lang" {
            let value = iter.next().ok_or(lang)?;
            lang = Lang::parse(value.as_ref()).ok_or(lang)?;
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
    })
}

fn print_help(lang: Lang) {
    let s = strings(lang);
    println!(
        "flashshot {}\n{}",
        env!("CARGO_PKG_VERSION"),
        s.cli_help_body
    );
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
        CliAction::Capture => {}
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_default_capture_and_lang_flags() {
        assert_eq!(
            parse_args::<[&str; 0], _>([], Lang::En),
            Ok(ParsedArgs {
                action: CliAction::Capture,
                lang: Lang::En
            })
        );
        assert_eq!(
            parse_args(["capture", "--lang", "es"], Lang::En),
            Ok(ParsedArgs {
                action: CliAction::Capture,
                lang: Lang::Es
            })
        );
        assert_eq!(
            parse_args(["--lang=es", "--help"], Lang::En),
            Ok(ParsedArgs {
                action: CliAction::Help,
                lang: Lang::Es
            })
        );
        assert_eq!(
            parse_args(["--version"], Lang::Es),
            Ok(ParsedArgs {
                action: CliAction::Version,
                lang: Lang::Es
            })
        );
    }

    #[test]
    fn rejects_invalid_lang_and_unknown_args() {
        assert!(parse_args(["--lang", "fr"], Lang::En).is_err());
        assert!(parse_args(["--lang"], Lang::En).is_err());
        assert!(parse_args(["--unknown"], Lang::En).is_err());
        assert!(parse_args(["capture", "--help"], Lang::En).is_err());
    }
}
