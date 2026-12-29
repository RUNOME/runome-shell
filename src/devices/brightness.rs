//! The brightness of a built-in screen.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, Sender, channel},
    thread,
};

use tracing::warn;
use zbus::Connection;

const BACKLIGHT_FOLDER: &str = "/sys/class/backlight";
/// Darker than this, some screens turn off.
const MIN_LEVEL: f32 = 0.01;

#[zbus::proxy(
    interface = "org.freedesktop.login1.Session",
    default_service = "org.freedesktop.login1",
    default_path = "/org/freedesktop/login1/session/auto"
)]
trait LoginSession {
    fn set_brightness(&self, subsystem: &str, name: &str, value: u32) -> zbus::Result<()>;
}

struct Backlight {
    folder: PathBuf,
    max: u32,
}

/// Ranks the ways to control a screen, since computers may offer several for the same one.
fn rank(folder: &Path) -> u8 {
    let kind = fs::read_to_string(folder.join("type")).unwrap_or_default();
    match kind.trim() {
        "firmware" => 0,
        "platform" => 1,
        _ => 2,
    }
}

fn read_number(file: &Path) -> Option<u32> {
    fs::read_to_string(file).ok()?.trim().parse().ok()
}

impl Backlight {
    fn find(parent: &Path) -> Option<Self> {
        let folders = fs::read_dir(parent).ok()?.flatten().map(|entry| entry.path());
        let folder = folders.min_by_key(|folder| (rank(folder), folder.clone()))?;
        let max = read_number(&folder.join("max_brightness")).filter(|max| *max > 0)?;
        Some(Self { folder, max })
    }

    fn level(&self) -> Option<f32> {
        read_number(&self.folder.join("brightness")).map(|value| value as f32 / self.max as f32)
    }

    fn value(&self, level: f32) -> u32 {
        ((level.clamp(MIN_LEVEL, 1.0) * self.max as f32).round() as u32).max(1)
    }
}

pub struct Brightness {
    backlight: Option<Backlight>,
    level: f32,
    values: Sender<(String, u32)>,
}

impl Brightness {
    pub fn start() -> io::Result<Self> {
        let (values, received) = channel();
        thread::Builder::new()
            .name("brightness".to_owned())
            .spawn(move || serve(&received))?;
        let mut brightness = Self {
            backlight: Backlight::find(Path::new(BACKLIGHT_FOLDER)),
            level: 1.0,
            values,
        };
        brightness.read();
        Ok(brightness)
    }

    /// Returns the level from 0 to 1, or nothing when the screen cannot be dimmed.
    pub fn level(&self) -> Option<f32> {
        self.backlight.as_ref().map(|_| self.level)
    }

    /// Reads the level again, since keys of the keyboard may change it directly.
    pub fn read(&mut self) {
        if let Some(level) = self.backlight.as_ref().and_then(Backlight::level) {
            self.level = level;
        }
    }

    pub fn set(&mut self, level: f32) {
        let Some(backlight) = &self.backlight else {
            return;
        };
        self.level = level.clamp(MIN_LEVEL, 1.0);
        let name = backlight.folder.file_name().unwrap_or_default().to_string_lossy();
        if self.values.send((name.into_owned(), backlight.value(level))).is_err() {
            warn!("The brightness cannot be changed any more");
        }
    }
}

fn serve(values: &Receiver<(String, u32)>) {
    while let Ok(value) = values.recv() {
        // Only the last of several waiting values matters.
        let (name, value) = values.try_iter().last().unwrap_or(value);
        let changed = zbus::block_on(async {
            let bus = Connection::system().await?;
            let session = LoginSessionProxy::new(&bus).await?;
            session.set_brightness("backlight", &name, value).await
        });
        if let Err(error) = changed {
            warn!(%error, "Could not change the brightness");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_screen_never_turns_off() {
        let backlight = Backlight {
            folder: PathBuf::new(),
            max: 20,
        };
        assert_eq!(backlight.value(0.0), 1);
        assert_eq!(backlight.value(0.5), 10);
        assert_eq!(backlight.value(3.0), 20);
    }
}
