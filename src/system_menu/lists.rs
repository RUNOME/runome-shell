//! The lists that open inside of the system menu.

use std::sync::mpsc::channel;

use runome_settings_daemon::client::{
    bluetooth::{BluetoothDevice, BluetoothRequest},
    pairing::PairingDesk,
    power_mode::PowerMode,
    sound::{Direction, SoundDevice},
    tunnels::{Tunnel, TunnelRequest},
    wifi::{Network, WifiRequest, WifiState},
};

use crate::{
    devices::Devices,
    session::Ending,
    targets::{SettingsPage, SubMenu},
};

/// More networks than this would not fit on a small screen.
const MAX_NETWORKS: usize = 8;

/// What a row of a list does.
#[derive(Clone, Debug, PartialEq)]
pub enum RowAction {
    Speaker(SoundDevice),
    Network(Network),
    StopHotspot,
    Device(BluetoothDevice),
    Tunnel(Tunnel),
    PowerMode(PowerMode),
    Suspend,
    SwitchUser,
    Leave(Ending),
    Settings(SettingsPage),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub symbol: Option<&'static str>,
    pub name: String,
    pub is_chosen: bool,
    /// Whether a line separates it from the rows above.
    pub is_apart: bool,
    pub action: RowAction,
}

impl Row {
    fn new(name: impl Into<String>, action: RowAction) -> Self {
        Self {
            symbol: None,
            name: name.into(),
            is_chosen: false,
            is_apart: false,
            action,
        }
    }
}

/// A list that replaces what was below its button.
#[derive(Clone, Debug, PartialEq)]
pub struct List {
    pub kind: SubMenu,
    pub title: &'static str,
    pub symbol: &'static str,
    pub is_on: bool,
    /// What the list says while it has nothing to choose from.
    pub hint: Option<&'static str>,
    pub rows: Vec<Row>,
}

/// Which ways to leave are offered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ways {
    /// Nobody can turn the computer off from here.
    LogOut,
    All,
    /// Other people use this computer too.
    Shared,
    /// Nobody is logged in.
    Computer,
}

fn leave_rows(ways: Ways) -> Vec<Row> {
    // The dots say that a question follows.
    let leave = |ending: Ending| Row::new(format!("{}…", ending.name()), RowAction::Leave(ending));
    let log_out = leave(Ending::LogOut);
    if ways == Ways::LogOut {
        return vec![log_out];
    }
    let mut rows = vec![
        Row::new("Suspend", RowAction::Suspend),
        leave(Ending::Restart),
        leave(Ending::PowerOff),
    ];
    if ways != Ways::Computer {
        rows.push(Row {
            is_apart: true,
            ..log_out
        });
    }
    if ways == Ways::Shared {
        rows.push(Row::new("Switch User…", RowAction::SwitchUser));
    }
    rows
}

/// Changes what belongs to the computer itself, where other rows do nothing.
pub fn use_device(action: RowAction, devices: &mut Devices) {
    match action {
        RowAction::StopHotspot => {
            if let Some(wifi) = &mut devices.wifi {
                wifi.request(WifiRequest::StopHotspot);
            }
        }
        RowAction::Speaker(speaker) => devices.sound.use_device(Direction::Output, &speaker),
        RowAction::Device(device) => devices.bluetooth.request(if device.is_connected {
            BluetoothRequest::Disconnect(device)
        } else {
            // Devices in the list are paired already and ask nothing.
            BluetoothRequest::Connect(device, PairingDesk::new(channel().0, || {}))
        }),
        RowAction::Tunnel(tunnel) => {
            let is_on = tunnel.is_on();
            devices.tunnels.request(TunnelRequest::Switch(tunnel, !is_on));
        }
        RowAction::PowerMode(mode) => devices.power_mode.request(mode),
        RowAction::Network(_)
        | RowAction::Suspend
        | RowAction::SwitchUser
        | RowAction::Leave(_)
        | RowAction::Settings(_) => {}
    }
}

/// Lists the networks to join, or the way to end the network that this computer makes itself.
fn wireless_rows(state: &WifiState) -> Vec<Row> {
    if state.hotspot.is_some() {
        return vec![Row::new("Turn Off Hotspot", RowAction::StopHotspot)];
    }
    network_rows(&state.networks)
}

fn network_rows(networks: &[Network]) -> Vec<Row> {
    let row = |network: &Network| Row {
        symbol: Some(network.symbol()),
        is_chosen: network.is_connected,
        ..Row::new(&network.name, RowAction::Network(network.clone()))
    };
    networks.iter().take(MAX_NETWORKS).map(row).collect()
}

fn device_rows(devices: &[BluetoothDevice]) -> Vec<Row> {
    let row = |device: &BluetoothDevice| Row {
        symbol: Some(device.symbol()),
        is_chosen: device.is_connected,
        ..Row::new(&device.name, RowAction::Device(device.clone()))
    };
    // New devices are paired in the settings, where their questions are asked.
    devices.iter().filter(|device| device.is_paired).map(row).collect()
}

fn tunnel_rows(tunnels: &[Tunnel]) -> Vec<Row> {
    let row = |tunnel: &Tunnel| Row {
        is_chosen: tunnel.is_on(),
        ..Row::new(&tunnel.name, RowAction::Tunnel(tunnel.clone()))
    };
    tunnels.iter().map(row).collect()
}

fn speaker_rows(outputs: &[SoundDevice]) -> Vec<Row> {
    let row = |output: &SoundDevice| Row {
        is_chosen: output.is_used,
        ..Row::new(&output.label, RowAction::Speaker(output.clone()))
    };
    outputs.iter().map(row).collect()
}

fn power_mode_rows(devices: &Devices) -> Vec<Row> {
    let state = devices.power_mode.state();
    let row = |mode: &PowerMode| Row {
        symbol: Some(mode.symbol()),
        is_chosen: state.active == Some(*mode),
        ..Row::new(mode.name(), RowAction::PowerMode(*mode))
    };
    state.available.iter().map(row).collect()
}

fn settings_row(name: &str, page: SettingsPage) -> Row {
    Row {
        is_apart: true,
        ..Row::new(name, RowAction::Settings(page))
    }
}

/// Returns what a list shows now, or nothing when its device is gone.
pub fn list(kind: SubMenu, devices: Option<&Devices>, ways: Ways, has_settings: bool) -> Option<List> {
    let list = |title, symbol, is_on, rows| List {
        kind,
        title,
        symbol,
        is_on,
        hint: None,
        rows,
    };
    if kind == SubMenu::Leave {
        let rows = leave_rows(ways);
        return Some(list("Power Off", "system-shutdown-symbolic", false, rows));
    }
    let devices = devices?;
    let (mut list, settings) = match kind {
        SubMenu::Leave => return None,
        SubMenu::Speaker => {
            let state = devices.sound.state();
            let symbol = state.speaker?.symbol();
            let list = list("Sound Output", symbol, false, speaker_rows(&state.outputs));
            (list, settings_row("Sound Settings", SettingsPage::Sound))
        }
        SubMenu::Wireless => {
            let symbol = "network-wireless-signal-excellent-symbolic";
            let is_on = devices.network.state().is_on;
            let state = devices.wifi.as_ref().map(|wifi| wifi.state());
            let rows = state.map(wireless_rows).unwrap_or_default();
            let hint = match (is_on, rows.is_empty()) {
                (false, _) => Some("Wi-Fi is off"),
                (true, true) => Some("Searching for networks…"),
                (true, false) => None,
            };
            let list = List {
                hint,
                ..list("Wi-Fi", symbol, is_on, rows)
            };
            (list, settings_row("All Networks", SettingsPage::Wireless))
        }
        SubMenu::Bluetooth => {
            let state = devices.bluetooth.state();
            let rows = device_rows(&state.devices);
            let hint = match (state.is_on, rows.is_empty()) {
                (false, _) => Some("Turn on Bluetooth to connect to devices"),
                (true, true) => Some("No available or connected devices"),
                (true, false) => None,
            };
            let rows = if state.is_on { rows } else { Vec::new() };
            let list = List {
                hint,
                ..list("Bluetooth", "bluetooth-active-symbolic", state.is_on, rows)
            };
            (list, settings_row("Bluetooth Settings", SettingsPage::Bluetooth))
        }
        SubMenu::Tunnels => {
            let tunnels = devices.tunnels.state();
            let is_on = tunnels.iter().any(Tunnel::is_on);
            let list = list("VPN", "network-vpn-symbolic", is_on, tunnel_rows(tunnels));
            (list, settings_row("VPN Settings", SettingsPage::Network))
        }
        SubMenu::PowerMode => {
            let mode = devices.power_mode.state().active?;
            let is_on = mode != PowerMode::Balanced;
            let list = list("Power Mode", mode.symbol(), is_on, power_mode_rows(devices));
            (list, settings_row("Power Settings", SettingsPage::Power))
        }
    };
    if has_settings {
        list.rows.push(settings);
    }
    Some(list)
}

#[cfg(test)]
mod tests {
    use runome_settings_daemon::client::wifi::Hotspot;

    use super::*;

    #[test]
    fn a_desktop_without_a_session_can_only_log_out() {
        let names = |ways| {
            let list = list(SubMenu::Leave, None, ways, true).expect("there is always a way out");
            list.rows.into_iter().map(|row| row.name).collect::<Vec<_>>()
        };
        assert_eq!(names(Ways::LogOut), ["Log Out…"]);
        assert_eq!(names(Ways::All), ["Suspend", "Restart…", "Power Off…", "Log Out…"]);
        assert_eq!(names(Ways::Shared).last().map(String::as_str), Some("Switch User…"));
        assert_eq!(names(Ways::Computer), ["Suspend", "Restart…", "Power Off…"]);
    }

    #[test]
    fn a_hotspot_takes_the_place_of_the_networks() {
        let mut state = WifiState {
            networks: vec![Network::default()],
            ..WifiState::default()
        };
        assert!(matches!(wireless_rows(&state)[0].action, RowAction::Network(_)));
        state.hotspot = Some(Hotspot::default());
        assert_eq!(wireless_rows(&state)[0].action, RowAction::StopHotspot);
    }

    #[test]
    fn lists_of_missing_devices_do_not_open() {
        assert_eq!(list(SubMenu::Bluetooth, None, Ways::All, true), None);
    }
}
