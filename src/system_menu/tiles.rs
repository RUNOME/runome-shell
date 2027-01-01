//! The buttons of the system menu that show whether something is on.

use rlibadwaita::ColorScheme;
use runome_settings_daemon::client::power_mode::PowerMode;

use crate::{
    devices::Devices,
    targets::{SubMenu, Target},
};

/// The picture on a tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileSymbol {
    Named(&'static str),
    /// A circle that is filled on one side, for light and dark.
    HalfCircle,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    pub target: Target,
    pub symbol: TileSymbol,
    pub name: String,
    pub detail: Option<String>,
    pub is_on: bool,
    /// The list behind the arrow, if there is one.
    pub list: Option<SubMenu>,
}

impl Tile {
    fn new(target: Target, name: &str, symbol: &'static str, is_on: bool) -> Self {
        Self {
            target,
            symbol: TileSymbol::Named(symbol),
            name: name.to_owned(),
            detail: None,
            is_on,
            list: None,
        }
    }

    fn with_list(self, list: SubMenu, detail: Option<String>) -> Self {
        Self {
            list: Some(list),
            detail,
            ..self
        }
    }
}

/// What the user can switch in the menu besides devices.
#[derive(Clone, Copy, Debug)]
pub struct Switches {
    pub scheme: ColorScheme,
    pub has_night_light: bool,
    pub is_rotation_locked: bool,
    pub tiles_windows: bool,
    pub is_do_not_disturb: bool,
}

fn wired_tile(devices: &Devices) -> Option<Tile> {
    let state = devices.wired.state();
    let usable = state
        .devices
        .iter()
        .filter(|device| device.has_cable || device.is_connected);
    let is_on = usable.clone().any(|device| device.is_connected);
    (usable.count() > 0).then(|| Tile::new(Target::Wired, "Wired", "network-wired-symbolic", is_on))
}

fn wireless_tile(devices: &Devices) -> Option<Tile> {
    let wireless = devices.network.state();
    let symbol = if wireless.is_on {
        "network-wireless-signal-excellent-symbolic"
    } else {
        "network-wireless-disabled-symbolic"
    };
    let name = wireless.name.clone().filter(|_| wireless.is_on);
    let tile = Tile::new(Target::Wireless, "Wi-Fi", symbol, wireless.is_on);
    wireless.has_card.then(|| tile.with_list(SubMenu::Wireless, name))
}

fn bluetooth_tile(devices: &Devices) -> Option<Tile> {
    let bluetooth = devices.bluetooth.state();
    let symbol = if bluetooth.is_on {
        "bluetooth-active-symbolic"
    } else {
        "bluetooth-disabled-symbolic"
    };
    let connected = match bluetooth.connected()[..] {
        [] => None,
        [device] => Some(device.to_owned()),
        ref devices => Some(format!("{} Connected", devices.len())),
    };
    let tile = Tile::new(Target::Bluetooth, "Bluetooth", symbol, bluetooth.is_on);
    let has_adapter = bluetooth.adapter.is_some();
    has_adapter.then(|| tile.with_list(SubMenu::Bluetooth, connected))
}

fn tunnels_tile(devices: &Devices) -> Option<Tile> {
    let tunnels = devices.tunnels.state();
    let running = tunnels.iter().find(|tunnel| tunnel.is_on());
    let symbol = if running.is_some() {
        "network-vpn-symbolic"
    } else {
        "network-vpn-disabled-symbolic"
    };
    let shown = running.or(tunnels.first())?;
    let tile = Tile::new(Target::Tunnels, "VPN", symbol, running.is_some());
    Some(tile.with_list(SubMenu::Tunnels, Some(shown.name.clone())))
}

fn power_mode_tile(devices: &Devices) -> Option<Tile> {
    let mode = devices.power_mode.state().active?;
    let tile = Tile::new(
        Target::PowerMode,
        "Power Mode",
        mode.symbol(),
        mode != PowerMode::Balanced,
    );
    Some(tile.with_list(SubMenu::PowerMode, Some(mode.name().to_owned())))
}

fn rotation_tile(devices: &Devices, is_locked: bool) -> Option<Tile> {
    let symbol = if is_locked {
        "rotation-locked-symbolic"
    } else {
        "rotation-allowed-symbolic"
    };
    let has_sensor = devices.orientation.state().has_sensor;
    has_sensor.then(|| Tile::new(Target::RotationLock, "Auto Rotate", symbol, !is_locked))
}

fn airplane_tile(devices: &Devices) -> Option<Tile> {
    let is_on = devices.airplane.is_on()?;
    let symbol = "airplane-mode-symbolic";
    Some(Tile::new(Target::Airplane, "Airplane Mode", symbol, is_on))
}

fn keyboard_light_tile(devices: &Devices) -> Option<Tile> {
    let level = devices.keyboard_light.level()?;
    let symbol = "keyboard-brightness-symbolic";
    Some(Tile::new(Target::KeyboardLight, "Keyboard", symbol, level > 0.0))
}

/// Lists the tiles that make the login screen easier to use.
pub fn assistance_tiles(has_large_text: bool, has_keyboard: bool) -> Vec<Tile> {
    let large_text = Tile::new(
        Target::LargeText,
        "Large Text",
        "font-x-generic-symbolic",
        has_large_text,
    );
    let keyboard = Tile::new(
        Target::ScreenKeyboard,
        "Screen Keyboard",
        "input-keyboard-symbolic",
        has_keyboard,
    );
    vec![large_text, keyboard]
}

/// Lists the tiles that change the desktop of a user.
fn personal_tiles(switches: Switches) -> [Tile; 4] {
    let night_light = Tile::new(
        Target::NightLight,
        "Night Light",
        "night-light-symbolic",
        switches.has_night_light,
    );
    let dark_style = Tile {
        symbol: TileSymbol::HalfCircle,
        ..Tile::new(
            Target::DarkStyle,
            "Dark Style",
            "",
            switches.scheme == ColorScheme::Dark,
        )
    };
    let do_not_disturb = Tile::new(
        Target::DoNotDisturb,
        "Do Not Disturb",
        "notifications-disabled-symbolic",
        switches.is_do_not_disturb,
    );
    let side_by_side = Tile::new(
        Target::Tiling,
        "Side by Side",
        "view-dual-symbolic",
        switches.tiles_windows,
    );
    [night_light, dark_style, do_not_disturb, side_by_side]
}

/// Lists the tiles for what this computer has, without those of a user while nobody is logged in.
pub fn tiles(devices: Option<&Devices>, switches: Option<Switches>) -> Vec<Tile> {
    let of_devices = |find: fn(&Devices) -> Option<Tile>| devices.and_then(find);
    let [night_light, dark_style, do_not_disturb, side_by_side] =
        switches.map_or([const { None }; 4], |switches| personal_tiles(switches).map(Some));
    let rotation = devices.zip(switches);
    let tiles = [
        of_devices(wired_tile),
        of_devices(wireless_tile),
        of_devices(bluetooth_tile),
        of_devices(tunnels_tile),
        of_devices(power_mode_tile),
        night_light,
        dark_style,
        do_not_disturb,
        of_devices(airplane_tile),
        rotation.and_then(|(devices, switches)| rotation_tile(devices, switches.is_rotation_locked)),
        of_devices(keyboard_light_tile),
        side_by_side,
    ];
    tiles.into_iter().flatten().collect()
}
