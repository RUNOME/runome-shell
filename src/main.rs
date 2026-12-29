//! The RNOME desktop shell.

mod app_system;
mod background;
mod devices;
mod end_dialog;
mod layout;
mod level_popup;
mod lock_screen;
mod login;
mod menus;
mod notifications;
mod overview;
mod painter;
mod panel;
mod scene;
mod service_link;
mod session;
mod settings;
mod shell;
mod status;
mod switcher;
mod system_menu;
mod targets;
mod title_bars;
mod unlock;
mod window_layout;

use std::{env, path::PathBuf, process::ExitCode};

use rmutter::{Compositor, Display};
use tracing::error;
use tracing_subscriber::EnvFilter;

use crate::shell::{RnomeShell, Role};

const HELP: &str = "rnome-shell, the RNOME desktop shell

Usage: rnome-shell [options] [-- program arguments...]

  --wallpaper FILE  Show a picture behind the windows
  --scale NUMBER    Draw everything larger, such as 1.25 or 2
  --nested          Run in a window even if no other desktop is found
  --session         Take part in the session of the rnome-session program
  --help            Show this text

The desktop runs in a window when another desktop is running, and on the whole screen otherwise.";

const SCALE_RANGE: std::ops::RangeInclusive<f64> = 0.5..=4.0;

#[derive(Debug, Default, PartialEq)]
struct Options {
    wallpaper: Option<PathBuf>,
    scale: Option<f64>,
    /// A program to start with the desktop.
    program: Vec<String>,
    is_nested: bool,
    is_in_session: bool,
    is_help: bool,
}

fn parse_options(arguments: impl IntoIterator<Item = String>) -> Result<Options, String> {
    let mut options = Options::default();
    let mut arguments = arguments.into_iter();
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--help" | "-h" => options.is_help = true,
            "--nested" => options.is_nested = true,
            "--session" => options.is_in_session = true,
            "--wallpaper" => {
                let file = arguments.next().ok_or("--wallpaper needs a file")?;
                options.wallpaper = Some(file.into());
            }
            "--scale" => {
                let scale = arguments.next().and_then(|value| value.parse().ok());
                let is_valid = |scale: &f64| SCALE_RANGE.contains(scale);
                options.scale = Some(scale.filter(is_valid).ok_or("--scale needs a number from 0.5 to 4")?);
            }
            "--" => options.program = arguments.by_ref().collect(),
            unknown => return Err(format!("Unknown option {unknown}, see --help")),
        }
    }
    Ok(options)
}

/// Returns whether another desktop is running that can show a window.
fn is_inside_desktop() -> bool {
    ["WAYLAND_DISPLAY", "WAYLAND_SOCKET", "DISPLAY"]
        .iter()
        .any(|name| env::var_os(name).is_some_and(|value| !value.is_empty()))
}

fn main() -> ExitCode {
    let options = match parse_options(env::args().skip(1)) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::FAILURE;
        }
    };
    if options.is_help {
        println!("{HELP}");
        return ExitCode::SUCCESS;
    }
    let filter = EnvFilter::try_from_env("RNOME_LOG").unwrap_or_else(|_| EnvFilter::new("info,smithay=warn"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .init();
    let is_window = options.is_nested || is_inside_desktop();
    let role = Role {
        is_in_session: options.is_in_session,
        owns_screen: !is_window,
    };
    let shell = RnomeShell::new(options.wallpaper.as_deref(), options.program, role);
    let display = if is_window {
        let scale = options.scale.unwrap_or(1.0);
        Display::Window { scale }
    } else {
        Display::Screen { scale: options.scale }
    };
    match Compositor::run(Box::new(shell), display) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            error!(%error, "The desktop stopped");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Result<Options, String> {
        parse_options(line.split_whitespace().map(str::to_owned))
    }

    #[test]
    fn a_program_follows_the_options() {
        let options = parse("--scale 1.5 -- foot --title x").expect("the options are valid");
        assert_eq!(options.scale, Some(1.5));
        assert_eq!(options.program, ["foot", "--title", "x"]);
    }

    #[test]
    fn mistakes_are_reported() {
        assert!(parse("--scale 90").is_err());
        assert!(parse("--wallpaper").is_err());
        assert!(parse("--nonsense").is_err());
    }
}
