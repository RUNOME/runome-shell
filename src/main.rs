//! The RNOME desktop shell.

mod app_system;
mod background;
mod layout;
mod menus;
mod overview;
mod painter;
mod panel;
mod scene;
mod shell;
mod status;
mod switcher;
mod targets;
mod window_layout;

use std::{env, path::PathBuf, process::ExitCode};

use rmutter::Compositor;
use tracing::error;
use tracing_subscriber::EnvFilter;

use crate::shell::RnomeShell;

const HELP: &str = "rnome-shell, the RNOME desktop shell

Usage: rnome-shell [options] [-- program arguments...]

  --wallpaper FILE  Show a picture behind the windows
  --scale NUMBER    Draw everything larger, such as 1.25 or 2
  --help            Show this text

The desktop runs in a window of the desktop you are using now.";

const SCALE_RANGE: std::ops::RangeInclusive<f64> = 0.5..=4.0;

#[derive(Debug, Default, PartialEq)]
struct Options {
    wallpaper: Option<PathBuf>,
    scale: Option<f64>,
    /// A program to start with the desktop.
    program: Vec<String>,
    is_help: bool,
}

fn parse_options(arguments: impl IntoIterator<Item = String>) -> Result<Options, String> {
    let mut options = Options::default();
    let mut arguments = arguments.into_iter();
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--help" | "-h" => options.is_help = true,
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
    let shell = RnomeShell::new(options.wallpaper.as_deref());
    let scale = options.scale.unwrap_or(1.0);
    let result = Compositor::run_nested(Box::new(shell), scale, |compositor| {
        compositor.launch(&options.program);
    });
    match result {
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
