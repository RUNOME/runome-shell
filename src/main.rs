//! The RUNOME desktop shell.

mod agenda;
mod app_grid;
mod background;
mod bindings;
mod calendar_cards;
mod context_menu;
mod dash;
mod devices;
mod dialog_parts;
mod end_dialog;
mod entry_dialog;
mod fading;
mod favorites;
mod focus;
mod greeter;
mod image_data;
mod key_monitor;
mod layout;
mod level_popup;
mod lock_screen;
mod login;
mod menus;
mod new_event;
mod night;
mod notifications;
mod overview;
mod painter;
mod panel;
mod permission;
mod portraits;
mod prompt;
mod recording;
mod run_dialog;
mod scene;
mod screen_keyboard;
mod screen_use;
mod screenshot;
mod search;
mod session;
mod sharing;
mod shell;
mod status;
mod stuck_dialog;
mod swipe;
mod switcher;
mod system_menu;
mod targets;
#[cfg(test)]
mod test_program;
mod title_bars;
mod typing;
mod unlock;
mod wellbeing;
mod window_layout;

use std::{env, path::PathBuf, process::ExitCode, time::Duration};

use jiff::ZonedDateTime;
use rdm::messages::GREETER_SOCKET;
use rmutter::{Compositor, Display, Shell};
use rustix::process::{Signal, set_parent_process_death_signal};
use tracing::{error, warn};
use tracing_subscriber::EnvFilter;

use crate::{
    greeter::Greeter,
    shell::{Role, RunomeShell},
};

const HELP: &str = "runome-shell, the RUNOME desktop shell

Usage: runome-shell [options] [-- program arguments...]

  --wallpaper FILE  Show a picture behind the windows
  --scale NUMBER    Draw everything larger, such as 1.25 or 2
  --nested          Run in a window even if no other desktop is found
  --session         Take part in the session of the runome-session program
  --greeter         Show the login screen of the rdm login manager instead of a desktop
  --socket FILE     Where the login screen finds the login manager
  --help            Show this text

The desktop runs in a window when another desktop is running, and on the whole screen otherwise.";

const SECONDS_PER_MINUTE: u64 = 60;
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
    is_greeter: bool,
    /// The place of the login manager.
    socket: Option<PathBuf>,
}

fn parse_options(arguments: impl IntoIterator<Item = String>) -> Result<Options, String> {
    let mut options = Options::default();
    let mut arguments = arguments.into_iter();
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--help" | "-h" => options.is_help = true,
            "--greeter" => options.is_greeter = true,
            "--socket" => options.socket = Some(arguments.next().ok_or("--socket needs a file")?.into()),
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

/// Returns the time until the clock shows something else.
fn until_next_minute(now: &ZonedDateTime) -> Duration {
    let second = u64::try_from(now.second()).unwrap_or_default();
    Duration::from_secs(SECONDS_PER_MINUTE.saturating_sub(second).max(1))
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
    let filter = EnvFilter::try_from_env("RUNOME_LOG").unwrap_or_else(|_| EnvFilter::new("info,smithay=warn"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .init();
    if (options.is_in_session || options.is_greeter)
        && let Err(error) = set_parent_process_death_signal(Some(Signal::TERM))
    {
        warn!(%error, "The desktop may stay when its session process is gone");
    }
    let is_window = options.is_nested || is_inside_desktop();
    let role = Role {
        is_in_session: options.is_in_session,
        owns_screen: !is_window,
    };
    let shell: Box<dyn Shell> = if options.is_greeter {
        let socket = options.socket.unwrap_or_else(|| GREETER_SOCKET.into());
        Box::new(Greeter::new(socket))
    } else {
        Box::new(RunomeShell::new(options.wallpaper.as_deref(), options.program, role))
    };
    let display = if is_window {
        Display::Window { scale: options.scale }
    } else {
        Display::Screen { scale: options.scale }
    };
    match Compositor::run(shell, display) {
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
