//! The settings the user chose, kept by rnome-settings-daemon.

use std::{path::PathBuf, time::Duration};

use rlibadwaita::ColorScheme;
use zbus::Connection;

use crate::service_link::{Bus, Service};

const DEFAULT_LOCK_MINUTES: u32 = 5;

#[zbus::proxy(
    interface = "org.rnome.Settings",
    default_service = "org.rnome.Settings",
    default_path = "/org/rnome/Settings"
)]
trait SettingsStore {
    #[zbus(property(emits_changed_signal = "false"))]
    fn is_dark(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn set_is_dark(&self, is_dark: bool) -> zbus::Result<()>;
    #[zbus(property(emits_changed_signal = "false"))]
    fn lock_after_minutes(&self) -> zbus::Result<u32>;
    #[zbus(property(emits_changed_signal = "false"))]
    fn wallpaper(&self) -> zbus::Result<String>;
}

/// The defaults apply until the settings service answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub scheme: ColorScheme,
    lock_after_minutes: u32,
    /// A picture file, or nothing for the plain background.
    pub wallpaper: Option<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            scheme: ColorScheme::Dark,
            lock_after_minutes: DEFAULT_LOCK_MINUTES,
            wallpaper: None,
        }
    }
}

impl Settings {
    /// Returns how long nobody uses the computer before the screen locks, or nothing for never.
    pub fn lock_after(&self) -> Option<Duration> {
        let time = Duration::from_mins(u64::from(self.lock_after_minutes));
        (!time.is_zero()).then_some(time)
    }
}

pub struct SettingsService;

impl Service for SettingsService {
    const BUS: Bus = Bus::Session;
    const BUS_NAME: &'static str = "org.rnome.Settings";
    const WATCHED_PATH: Option<&'static str> = Some("/org/rnome/Settings");
    /// Nothing while the service does not run.
    type State = Option<Settings>;
    type Request = ColorScheme;

    async fn read(bus: &Connection) -> zbus::Result<Option<Settings>> {
        let store = SettingsStoreProxy::new(bus).await?;
        let wallpaper = store.wallpaper().await?;
        Ok(Some(Settings {
            scheme: if store.is_dark().await? {
                ColorScheme::Dark
            } else {
                ColorScheme::Light
            },
            lock_after_minutes: store.lock_after_minutes().await?,
            wallpaper: (!wallpaper.is_empty()).then(|| wallpaper.into()),
        }))
    }

    async fn apply(bus: &Connection, scheme: &ColorScheme) -> zbus::Result<()> {
        let store = SettingsStoreProxy::new(bus).await?;
        store.set_is_dark(*scheme == ColorScheme::Dark).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_minutes_means_never() {
        let settings = |lock_after_minutes| Settings {
            lock_after_minutes,
            ..Settings::default()
        };
        assert_eq!(settings(0).lock_after(), None);
        assert_eq!(settings(2).lock_after(), Some(Duration::from_mins(2)));
    }
}
