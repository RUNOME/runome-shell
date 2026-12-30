//! The state of the computer, as shown in the panel.

use std::{fs, path::Path};

const POWER_FOLDER: &str = "/sys/class/power_supply";
const NETWORK_FOLDER: &str = "/sys/class/net";
/// Battery symbols exist for every tenth percent.
const BATTERY_SYMBOL_STEP: u32 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    pub percent: u32,
    pub is_charging: bool,
    /// Whether the computer runs on it now.
    pub is_discharging: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Network {
    Wired,
    Wireless,
    Offline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status {
    pub battery: Option<Battery>,
    pub network: Network,
}

fn read(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok().map(|text| text.trim().to_owned())
}

impl Battery {
    /// Reads the battery that powers the computer, skipping those of mice and headsets.
    fn read() -> Option<Self> {
        let supplies = fs::read_dir(POWER_FOLDER).ok()?.flatten();
        supplies.map(|entry| entry.path()).find_map(|folder| {
            let is_battery = read(&folder.join("type"))? == "Battery";
            let is_accessory = read(&folder.join("scope")).is_some_and(|scope| scope == "Device");
            if !is_battery || is_accessory {
                return None;
            }
            let status = read(&folder.join("status")).unwrap_or_default();
            Some(Self {
                percent: read(&folder.join("capacity"))?.parse().ok()?,
                is_charging: status == "Charging",
                is_discharging: status == "Discharging",
            })
        })
    }

    pub fn symbol(self) -> String {
        let level = (self.percent.min(100) + BATTERY_SYMBOL_STEP / 2) / BATTERY_SYMBOL_STEP * BATTERY_SYMBOL_STEP;
        let charging = if self.is_charging { "-charging" } else { "" };
        format!("battery-level-{level}{charging}-symbolic")
    }
}

impl Network {
    fn read() -> Self {
        let devices = fs::read_dir(NETWORK_FOLDER).into_iter().flatten().flatten();
        let mut network = Network::Offline;
        for folder in devices.map(|entry| entry.path()) {
            // Only real network cards have a device folder.
            let is_up = read(&folder.join("operstate")).is_some_and(|state| state == "up");
            if !is_up || !folder.join("device").exists() {
                continue;
            }
            if !folder.join("wireless").exists() {
                return Network::Wired;
            }
            network = Network::Wireless;
        }
        network
    }

    pub fn symbol(self) -> &'static str {
        match self {
            Network::Wired => "network-wired-symbolic",
            Network::Wireless => "network-wireless-symbolic",
            Network::Offline => "network-offline-symbolic",
        }
    }
}

impl Status {
    pub fn read() -> Self {
        Self {
            battery: Battery::read(),
            network: Network::read(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn battery_symbols_are_rounded_to_tens() {
        let battery = |percent, is_charging| Battery {
            percent,
            is_charging,
            is_discharging: !is_charging,
        };
        assert_eq!(battery(84, false).symbol(), "battery-level-80-symbolic");
        assert_eq!(battery(96, true).symbol(), "battery-level-100-charging-symbolic");
        assert_eq!(battery(130, false).symbol(), "battery-level-100-symbolic");
    }
}
