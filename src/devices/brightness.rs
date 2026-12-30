//! The brightness of a built-in screen and of the light under the keys.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, Sender, channel},
    thread,
};

use tracing::warn;
use zbus::Connection;

const CLASS_FOLDER: &str = "/sys/class";
const KEYBOARD_LIGHT_ENDING: &str = "kbd_backlight";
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Light {
    Screen,
    Keyboard,
}

impl Light {
    /// Returns the name the system has for this kind of device.
    fn subsystem(self) -> &'static str {
        match self {
            Light::Screen => "backlight",
            Light::Keyboard => "leds",
        }
    }

    /// Returns the darkest level, which leaves a screen on.
    fn min_level(self) -> f32 {
        match self {
            Light::Screen => MIN_LEVEL,
            Light::Keyboard => 0.0,
        }
    }

    fn is_at(self, folder: &Path) -> bool {
        self == Light::Screen || folder.to_string_lossy().ends_with(KEYBOARD_LIGHT_ENDING)
    }
}

struct Backlight {
    kind: Light,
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
    fn find(kind: Light) -> Option<Self> {
        let parent = Path::new(CLASS_FOLDER).join(kind.subsystem());
        let folders = fs::read_dir(parent).ok()?.flatten().map(|entry| entry.path());
        let folders = folders.filter(|folder| kind.is_at(folder));
        let folder = folders.min_by_key(|folder| (rank(folder), folder.clone()))?;
        let max = read_number(&folder.join("max_brightness")).filter(|max| *max > 0)?;
        Some(Self { kind, folder, max })
    }

    fn level(&self) -> Option<f32> {
        read_number(&self.folder.join("brightness")).map(|value| value as f32 / self.max as f32)
    }

    fn value(&self, level: f32) -> u32 {
        let min_level = self.kind.min_level();
        // The lowest step of a screen may already be dark.
        let min_value = u32::from(min_level > 0.0);
        ((level.clamp(min_level, 1.0) * self.max as f32).round() as u32).max(min_value)
    }
}

/// The kind of device, its name and its new value.
type Change = (Light, String, u32);

pub struct Brightness {
    backlight: Option<Backlight>,
    level: f32,
    /// How bright it was before it was switched off.
    level_when_on: f32,
    values: Sender<Change>,
}

impl Brightness {
    pub fn start(kind: Light) -> io::Result<Self> {
        let (values, received) = channel();
        thread::Builder::new()
            .name("brightness".to_owned())
            .spawn(move || serve(&received))?;
        let mut brightness = Self {
            backlight: Backlight::find(kind),
            level: 1.0,
            level_when_on: 1.0,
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
        self.level = level.clamp(backlight.kind.min_level(), 1.0);
        let name = backlight.folder.file_name().unwrap_or_default().to_string_lossy();
        let change = (backlight.kind, name.into_owned(), backlight.value(level));
        if self.values.send(change).is_err() {
            warn!("The brightness cannot be changed any more");
        }
    }

    /// Switches the light off, or back to how it was.
    pub fn toggle(&mut self) {
        if self.level > 0.0 {
            self.level_when_on = self.level;
            self.set(0.0);
        } else {
            self.set(self.level_when_on);
        }
    }
}

fn serve(values: &Receiver<Change>) {
    while let Ok(value) = values.recv() {
        // Only the last of several waiting values matters.
        let (kind, name, value) = values.try_iter().last().unwrap_or(value);
        let changed = zbus::block_on(async {
            let bus = Connection::system().await?;
            let session = LoginSessionProxy::new(&bus).await?;
            session.set_brightness(kind.subsystem(), &name, value).await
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
    fn the_screen_never_turns_off_but_the_keyboard_does() {
        let backlight = |kind| Backlight {
            kind,
            folder: PathBuf::new(),
            max: 20,
        };
        let screen = backlight(Light::Screen);
        assert_eq!([0.0, 0.5, 3.0].map(|level| screen.value(level)), [1, 10, 20]);
        assert_eq!(backlight(Light::Keyboard).value(0.0), 0);
    }
}
