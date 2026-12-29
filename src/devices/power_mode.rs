//! Whether the computer saves power or runs fast, as managed by power-profiles-daemon.

use std::collections::HashMap;

use zbus::{Connection, OwnedVariant};

use crate::service_link::{Bus, Service};

#[zbus::proxy(
    interface = "org.freedesktop.UPower.PowerProfiles",
    default_service = "org.freedesktop.UPower.PowerProfiles",
    default_path = "/org/freedesktop/UPower/PowerProfiles"
)]
trait PowerProfiles {
    #[zbus(property(emits_changed_signal = "false"))]
    fn active_profile(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn set_active_profile(&self, name: &str) -> zbus::Result<()>;
    #[zbus(property(emits_changed_signal = "false"))]
    fn profiles(&self) -> zbus::Result<Vec<HashMap<String, OwnedVariant>>>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerMode {
    Saver,
    Balanced,
    Performance,
}

const MODES: [PowerMode; 3] = [PowerMode::Saver, PowerMode::Balanced, PowerMode::Performance];

impl PowerMode {
    fn profile(self) -> &'static str {
        match self {
            PowerMode::Saver => "power-saver",
            PowerMode::Balanced => "balanced",
            PowerMode::Performance => "performance",
        }
    }

    fn from_profile(name: &str) -> Option<Self> {
        MODES.into_iter().find(|mode| mode.profile() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            PowerMode::Saver => "Power Saver",
            PowerMode::Balanced => "Balanced",
            PowerMode::Performance => "Performance",
        }
    }

    pub fn symbol(self) -> &'static str {
        match self {
            PowerMode::Saver => "power-profile-power-saver-symbolic",
            PowerMode::Balanced => "power-profile-balanced-symbolic",
            PowerMode::Performance => "power-profile-performance-symbolic",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PowerModeState {
    pub active: Option<PowerMode>,
    pub available: Vec<PowerMode>,
}

impl PowerModeState {
    /// Returns the mode after the active one, going around at the end.
    pub fn next(&self) -> Option<PowerMode> {
        let position = self.available.iter().position(|mode| Some(*mode) == self.active);
        let next = position.map_or(0, |position| (position + 1) % self.available.len());
        self.available.get(next).copied()
    }
}

pub struct PowerModes;

impl Service for PowerModes {
    const BUS: Bus = Bus::Computer;
    const BUS_NAME: &'static str = "org.freedesktop.UPower.PowerProfiles";
    const WATCHED_PATH: Option<&'static str> = None;
    type State = PowerModeState;
    type Request = PowerMode;

    async fn read(bus: &Connection) -> zbus::Result<PowerModeState> {
        let service = PowerProfilesProxy::new(bus).await?;
        let profiles = service.profiles().await?;
        let names: Vec<String> = profiles
            .iter()
            .filter_map(|profile| profile.get("Profile")?.downcast_ref::<String>().ok())
            .collect();
        let is_available = |mode: &PowerMode| names.iter().any(|name| name == mode.profile());
        Ok(PowerModeState {
            active: PowerMode::from_profile(&service.active_profile().await?),
            available: MODES.into_iter().filter(is_available).collect(),
        })
    }

    async fn apply(bus: &Connection, mode: &PowerMode) -> zbus::Result<()> {
        PowerProfilesProxy::new(bus)
            .await?
            .set_active_profile(mode.profile())
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_go_around() {
        let mut state = PowerModeState {
            active: Some(PowerMode::Saver),
            available: vec![PowerMode::Saver, PowerMode::Balanced],
        };
        assert_eq!(state.next(), Some(PowerMode::Balanced));
        state.active = state.next();
        assert_eq!(state.next(), Some(PowerMode::Saver));
        assert_eq!(PowerModeState::default().next(), None);
    }
}
