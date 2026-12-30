//! The menu at the right of the panel with volume, brightness, radios and the ways to leave.

use rlibadwaita::ColorScheme;
use rmutter::Texture;
use rtk::{Canvas, Color, Point, Rect, Size, TextStyle, Weight};
use runome_settings_daemon::client::power_mode::PowerMode;

use crate::{
    devices::Devices,
    menus::round_button,
    painter::{Cached, Look, Painter, SMALL_TEXT_SIZE, TEXT_SIZE},
    panel::menu_rect,
    scene::Scene,
    session::Ending,
    status::Battery,
    targets::{SettingsPage, SliderKind, Target},
};

const WIDTH: f32 = 380.0;
const PADDING: f32 = 16.0;
const RADIUS: f32 = 24.0;
const SPACING: f32 = 12.0;
const BUTTON_SIZE: f32 = 32.0;
const SYMBOL_SIZE: f32 = 16.0;
const ROW_HEIGHT: f32 = 36.0;
const TILE_HEIGHT: f32 = 52.0;
const TILE_COLUMNS: usize = 2;

/// The picture on a tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TileSymbol {
    Named(&'static str),
    /// A circle that is filled on one side, for light and dark.
    HalfCircle,
}

/// A button that shows whether something is on.
#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    pub target: Target,
    symbol: TileSymbol,
    pub name: String,
    pub detail: Option<String>,
    pub is_on: bool,
    /// The settings behind the arrow, if there is one.
    pub page: Option<SettingsPage>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slider {
    pub kind: SliderKind,
    symbol: &'static str,
    /// How full the slider is, from 0 to 1.
    pub level: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SystemContent {
    pub look: Look,
    pub battery: Option<Battery>,
    pub hovered: Option<Target>,
    /// The ways to leave, which are empty until the user asks for them.
    pub power_items: &'static [Target],
    pub can_lock: bool,
    pub has_settings: bool,
    pub sliders: Vec<Slider>,
    pub tiles: Vec<Tile>,
}

/// Returns the ways to leave that work here.
pub fn power_items(has_session: bool) -> &'static [Target] {
    if has_session {
        &[
            Target::Suspend,
            Target::Leave(Ending::Restart),
            Target::Leave(Ending::PowerOff),
            Target::Leave(Ending::LogOut),
        ]
    } else {
        &[Target::Leave(Ending::LogOut)]
    }
}

fn power_item_name(item: Target) -> String {
    match item {
        // The dots say that a question follows.
        Target::Leave(ending) => format!("{}…", ending.name()),
        _ => "Suspend".to_owned(),
    }
}

pub fn slider_name(kind: SliderKind) -> &'static str {
    match kind {
        SliderKind::Volume => "Volume",
        SliderKind::Brightness => "Brightness",
    }
}

/// Lists the sliders for what this computer can change.
pub fn sliders(devices: &Devices) -> Vec<Slider> {
    let volume = devices.sound.state().speaker.map(|speaker| Slider {
        kind: SliderKind::Volume,
        symbol: speaker.symbol(),
        level: if speaker.is_muted { 0.0 } else { speaker.volume.min(1.0) },
    });
    let brightness = devices.brightness.level().map(|level| Slider {
        kind: SliderKind::Brightness,
        symbol: "display-brightness-symbolic",
        level,
    });
    volume.into_iter().chain(brightness).collect()
}

fn wireless_tile(devices: &Devices) -> Option<Tile> {
    let wireless = devices.network.state();
    wireless.has_card.then(|| Tile {
        target: Target::Wireless,
        symbol: TileSymbol::Named(if wireless.is_on {
            "network-wireless-signal-excellent-symbolic"
        } else {
            "network-wireless-disabled-symbolic"
        }),
        name: "Wi-Fi".to_owned(),
        detail: wireless.name.clone().filter(|_| wireless.is_on),
        is_on: wireless.is_on,
        page: Some(SettingsPage::Wireless),
    })
}

fn bluetooth_tile(devices: &Devices) -> Option<Tile> {
    let bluetooth = devices.bluetooth.state();
    bluetooth.adapter.is_some().then(|| Tile {
        target: Target::Bluetooth,
        symbol: TileSymbol::Named(if bluetooth.is_on {
            "bluetooth-active-symbolic"
        } else {
            "bluetooth-disabled-symbolic"
        }),
        name: "Bluetooth".to_owned(),
        detail: match bluetooth.connected()[..] {
            [] => None,
            [device] => Some(device.to_owned()),
            ref devices => Some(format!("{} devices", devices.len())),
        },
        is_on: bluetooth.is_on,
        page: Some(SettingsPage::Bluetooth),
    })
}

fn power_mode_tile(devices: &Devices) -> Option<Tile> {
    let mode = devices.power_mode.state().active?;
    Some(Tile {
        target: Target::PowerMode,
        symbol: TileSymbol::Named(mode.symbol()),
        name: "Power Mode".to_owned(),
        detail: Some(mode.name().to_owned()),
        is_on: mode != PowerMode::Balanced,
        page: None,
    })
}

fn rotation_tile(is_locked: bool) -> Tile {
    Tile {
        target: Target::RotationLock,
        symbol: TileSymbol::Named(if is_locked {
            "rotation-locked-symbolic"
        } else {
            "rotation-allowed-symbolic"
        }),
        name: "Auto Rotate".to_owned(),
        detail: None,
        is_on: !is_locked,
        page: None,
    }
}

/// What the user can switch in the menu besides devices.
#[derive(Clone, Copy, Debug)]
pub struct Switches {
    pub scheme: ColorScheme,
    pub has_night_light: bool,
    pub is_rotation_locked: bool,
    pub tiles_windows: bool,
}

/// Lists the tiles for what this computer has, with arrows only when there is a settings program.
pub fn tiles(devices: Option<&Devices>, switches: Switches, has_settings: bool) -> Vec<Tile> {
    let night_light = Tile {
        name: "Night Light".to_owned(),
        detail: None,
        symbol: TileSymbol::Named("night-light-symbolic"),
        is_on: switches.has_night_light,
        target: Target::NightLight,
        page: Some(SettingsPage::Displays),
    };
    let dark_style = Tile {
        target: Target::DarkStyle,
        symbol: TileSymbol::HalfCircle,
        name: "Dark Style".to_owned(),
        detail: None,
        is_on: switches.scheme == ColorScheme::Dark,
        page: None,
    };
    let tiling = Tile {
        target: Target::Tiling,
        symbol: TileSymbol::Named("view-dual-symbolic"),
        name: "Side by Side".to_owned(),
        detail: None,
        is_on: switches.tiles_windows,
        page: None,
    };
    let of_devices = devices
        .into_iter()
        .flat_map(|devices| {
            let has_sensor = devices.orientation.state().has_sensor;
            [
                wireless_tile(devices),
                bluetooth_tile(devices),
                power_mode_tile(devices),
                has_sensor.then(|| rotation_tile(switches.is_rotation_locked)),
            ]
        })
        .flatten();
    let mut tiles: Vec<_> = of_devices.chain([night_light, dark_style, tiling]).collect();
    if !has_settings {
        tiles.iter_mut().for_each(|tile| tile.page = None);
    }
    tiles
}

struct SliderLayout {
    button: Rect,
    track: Rect,
}

struct SystemLayout {
    size: Size,
    battery: Rect,
    power: Rect,
    lock: Rect,
    settings: Rect,
    /// The area behind the ways to leave.
    power_list: Rect,
    sliders: Vec<SliderLayout>,
    tiles: Vec<Rect>,
}

fn system_layout(content: &SystemContent) -> SystemLayout {
    let width = WIDTH - PADDING * 2.0;
    let mut y = PADDING + BUTTON_SIZE + SPACING;
    let list_height = content.power_items.len() as f32 * ROW_HEIGHT;
    let power_list = Rect::new(PADDING, y, width, list_height);
    if list_height > 0.0 {
        y += list_height + SPACING;
    }
    let sliders = content
        .sliders
        .iter()
        .enumerate()
        .map(|(index, _)| {
            let button = Rect::new(PADDING, y + index as f32 * ROW_HEIGHT, BUTTON_SIZE, BUTTON_SIZE);
            let track_x = button.right() + SPACING;
            let track = Rect::new(track_x, button.y, PADDING + width - track_x - SPACING, BUTTON_SIZE);
            SliderLayout { button, track }
        })
        .collect::<Vec<_>>();
    if let Some(last) = sliders.last() {
        y = last.button.bottom() + SPACING;
    }
    let tile_width = (width - SPACING) / TILE_COLUMNS as f32;
    let tiles = (0..content.tiles.len())
        .map(|index| {
            let (column, row) = (index % TILE_COLUMNS, index / TILE_COLUMNS);
            let x = PADDING + column as f32 * (tile_width + SPACING);
            Rect::new(x, y + row as f32 * (TILE_HEIGHT + SPACING), tile_width, TILE_HEIGHT)
        })
        .collect::<Vec<_>>();
    let bottom = tiles.last().map_or(y, Rect::bottom);
    let power = Rect::new(PADDING + width - BUTTON_SIZE, PADDING, BUTTON_SIZE, BUTTON_SIZE);
    SystemLayout {
        size: Size::new(WIDTH, bottom + PADDING),
        battery: Rect::new(PADDING, PADDING, width / 2.0, BUTTON_SIZE),
        lock: power.translated(-BUTTON_SIZE - SPACING, 0.0),
        settings: power.translated((-BUTTON_SIZE - SPACING) * if content.can_lock { 2.0 } else { 1.0 }, 0.0),
        power,
        power_list,
        sliders,
        tiles,
    }
}

/// Returns the part of a tile with the arrow.
fn arrow_rect(tile: Rect) -> Rect {
    const ARROW_WIDTH: f32 = 40.0;
    Rect::new(tile.right() - ARROW_WIDTH, tile.y, ARROW_WIDTH, tile.height)
}

fn draw_arrow(canvas: &mut Canvas, painter: &mut Painter, tile: Rect, ink: Color, is_hovered: bool) {
    const LIT_SIZE: f32 = 32.0;
    const LIT_OPACITY: f32 = 0.15;
    let center = arrow_rect(tile).center();
    if is_hovered {
        canvas.fill_circle(center, LIT_SIZE / 2.0, ink.with_opacity(LIT_OPACITY));
    }
    let symbol = Rect::centered_at(center, Size::new(SYMBOL_SIZE, SYMBOL_SIZE));
    painter.symbol(canvas, "go-next-symbolic", symbol, ink);
}

fn draw_tile(canvas: &mut Canvas, painter: &mut Painter, rect: Rect, tile: &Tile, hovered: Option<Target>) {
    const SYMBOL_MARGIN: f32 = 16.0;
    const TEXT_MARGIN: f32 = 10.0;
    const LINE_HEIGHT: f32 = 18.0;
    let palette = painter.palette();
    let (background, ink) = match (tile.is_on, hovered == Some(tile.target)) {
        (true, true) => (palette.accent_hover, palette.accent_text),
        (true, false) => (palette.accent, palette.accent_text),
        (false, true) => (palette.control_hover, palette.text),
        (false, false) => (palette.control, palette.text),
    };
    canvas.fill_rounded(rect, rect.height / 2.0, background);
    let symbol_y = rect.center().y - SYMBOL_SIZE / 2.0;
    let symbol_rect = Rect::new(rect.x + SYMBOL_MARGIN, symbol_y, SYMBOL_SIZE, SYMBOL_SIZE);
    match tile.symbol {
        TileSymbol::Named(name) => painter.symbol(canvas, name, symbol_rect, ink),
        TileSymbol::HalfCircle => canvas.fill_half_circle(symbol_rect, ink),
    }
    let text_x = symbol_rect.right() + TEXT_MARGIN;
    let text_end = match tile.page {
        Some(page) => {
            draw_arrow(canvas, painter, rect, ink, hovered == Some(Target::SettingsPage(page)));
            arrow_rect(rect).x
        }
        None => rect.right() - SYMBOL_MARGIN,
    };
    let text_width = text_end - text_x;
    let name_style = TextStyle::new(TEXT_SIZE, ink).weight(Weight::Bold);
    let Some(detail) = &tile.detail else {
        let name_rect = Rect::new(text_x, rect.y, text_width, rect.height);
        painter.text.draw(canvas, &tile.name, name_rect, name_style);
        return;
    };
    let name_rect = Rect::new(text_x, rect.center().y - LINE_HEIGHT, text_width, LINE_HEIGHT);
    painter.text.draw(canvas, &tile.name, name_rect, name_style);
    let detail_rect = name_rect.translated(0.0, LINE_HEIGHT);
    let detail_style = TextStyle::new(SMALL_TEXT_SIZE, ink);
    painter.text.draw(canvas, detail, detail_rect, detail_style);
}

/// Draws a bar that is filled up to a level.
pub fn draw_level(canvas: &mut Canvas, painter: &Painter, rect: Rect, level: f32) {
    let palette = painter.palette();
    let radius = rect.height / 2.0;
    canvas.fill_rounded(rect, radius, palette.control_hover);
    let filled = rect.width * level.clamp(0.0, 1.0);
    if filled >= rect.height {
        canvas.fill_rounded(Rect::new(rect.x, rect.y, filled, rect.height), radius, palette.accent);
    }
}

fn draw_slider(
    canvas: &mut Canvas,
    painter: &mut Painter,
    slider: &Slider,
    places: &SliderLayout,
    hovered: Option<Target>,
) {
    let is_button_hovered = slider.kind == SliderKind::Volume && hovered == Some(Target::MuteSpeaker);
    const TRACK_HEIGHT: f32 = 4.0;
    const KNOB_RADIUS: f32 = 9.0;
    const HALO_RADIUS: f32 = 14.0;
    const HALO_OPACITY: f32 = 0.25;
    round_button(canvas, painter, slider.symbol, places.button, is_button_hovered);
    let center = places.track.center();
    let line = Rect::centered_at(center, Size::new(places.track.width, TRACK_HEIGHT));
    draw_level(canvas, painter, line, slider.level);
    let knob = Point::new(line.x + line.width * slider.level, center.y);
    let color = painter.palette().text;
    if hovered == Some(Target::Slider(slider.kind)) {
        canvas.fill_circle(knob, HALO_RADIUS, color.with_opacity(HALO_OPACITY));
    }
    canvas.fill_circle(knob, KNOB_RADIUS, color);
}

/// Returns the level a slider gets when the pointer is at a position.
pub fn slider_level(track: Rect, x: f32) -> f32 {
    ((x - track.x) / track.width).clamp(0.0, 1.0)
}

fn draw_battery(canvas: &mut Canvas, painter: &mut Painter, battery: Battery, rect: Rect) {
    const TEXT_MARGIN: f32 = 8.0;
    let palette = painter.palette();
    let symbol_y = rect.center().y - SYMBOL_SIZE / 2.0;
    let symbol = Rect::new(rect.x, symbol_y, SYMBOL_SIZE, SYMBOL_SIZE);
    painter.symbol(canvas, &battery.symbol(), symbol, palette.text);
    let text = Rect::new(symbol.right() + TEXT_MARGIN, rect.y, rect.width, rect.height);
    let style = TextStyle::new(TEXT_SIZE, palette.text);
    painter.text.draw(canvas, &format!("{}%", battery.percent), text, style);
}

fn draw_system(content: &SystemContent, places: &SystemLayout, painter: &mut Painter) -> Texture {
    let hovers = |target| content.hovered == Some(target);
    let mut canvas = painter.popover(places.size, RADIUS);
    if let Some(battery) = content.battery {
        draw_battery(&mut canvas, painter, battery, places.battery);
    }
    let is_power_lit = hovers(Target::PowerButton) || !content.power_items.is_empty();
    let power_symbol = "system-shutdown-symbolic";
    round_button(&mut canvas, painter, power_symbol, places.power, is_power_lit);
    if content.can_lock {
        let is_lit = hovers(Target::LockButton);
        let lock_symbol = "system-lock-screen-symbolic";
        round_button(&mut canvas, painter, lock_symbol, places.lock, is_lit);
    }
    if content.has_settings {
        let is_lit = hovers(Target::SettingsButton);
        round_button(&mut canvas, painter, "emblem-system-symbolic", places.settings, is_lit);
    }
    draw_power_list(&mut canvas, painter, content, places.power_list);
    for (slider, place) in content.sliders.iter().zip(&places.sliders) {
        draw_slider(&mut canvas, painter, slider, place, content.hovered);
    }
    for (tile, rect) in content.tiles.iter().zip(&places.tiles) {
        draw_tile(&mut canvas, painter, *rect, tile, content.hovered);
    }
    Texture::new(&canvas)
}

/// Returns the place of one way to leave.
fn power_row(list: Rect, index: usize) -> Rect {
    Rect::new(list.x, list.y + index as f32 * ROW_HEIGHT, list.width, ROW_HEIGHT)
}

fn draw_power_list(canvas: &mut Canvas, painter: &mut Painter, content: &SystemContent, list: Rect) {
    const LIST_RADIUS: f32 = 12.0;
    if content.power_items.is_empty() {
        return;
    }
    let palette = painter.palette();
    canvas.fill_rounded(list, LIST_RADIUS, palette.control);
    let style = TextStyle::new(TEXT_SIZE, palette.text);
    for (index, item) in content.power_items.iter().enumerate() {
        let row = power_row(list, index);
        if content.hovered == Some(*item) {
            canvas.fill_rounded(row, LIST_RADIUS, palette.control_hover);
        }
        let name_rect = Rect::new(row.x + PADDING, row.y, row.width - PADDING * 2.0, row.height);
        painter.text.draw(canvas, &power_item_name(*item), name_rect, style);
    }
}

#[derive(Default)]
pub struct SystemMenu {
    picture: Cached<SystemContent>,
}

impl SystemMenu {
    pub fn paint(
        &mut self,
        content: SystemContent,
        button: Rect,
        screen_width: f32,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        let places = system_layout(&content);
        let rect = menu_rect(button, places.size, screen_width);
        let mut target = |place: Rect, target| scene.target(place.translated(rect.x, rect.y), target);
        target(places.power, Target::PowerButton);
        if content.can_lock {
            target(places.lock, Target::LockButton);
        }
        if content.has_settings {
            target(places.settings, Target::SettingsButton);
        }
        for (index, item) in content.power_items.iter().enumerate() {
            target(power_row(places.power_list, index), *item);
        }
        for (slider, place) in content.sliders.iter().zip(&places.sliders) {
            if slider.kind == SliderKind::Volume {
                target(place.button, Target::MuteSpeaker);
            }
            target(place.track, Target::Slider(slider.kind));
        }
        for (tile, place) in content.tiles.iter().zip(&places.tiles) {
            if let Some(page) = tile.page {
                target(arrow_rect(*place), Target::SettingsPage(page));
            }
            target(*place, tile.target);
        }
        scene.target(rect, Target::Surface);
        let texture = self
            .picture
            .get(content, |content| draw_system(content, &places, painter));
        scene.picture(&texture, rect, 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sliders_stop_at_their_ends() {
        let track = Rect::new(100.0, 0.0, 200.0, 32.0);
        assert_eq!(slider_level(track, 0.0), 0.0);
        assert_eq!(slider_level(track, 200.0), 0.5);
        assert_eq!(slider_level(track, 900.0), 1.0);
    }

    #[test]
    fn a_computer_without_devices_still_has_a_menu() {
        let content = SystemContent {
            look: Look {
                scheme: ColorScheme::Dark,
                accent: rlibadwaita::Accent::default(),
                scale: 1.0,
            },
            battery: None,
            hovered: None,
            power_items: &[],
            can_lock: false,
            has_settings: false,
            sliders: Vec::new(),
            tiles: tiles(
                None,
                Switches {
                    scheme: ColorScheme::Dark,
                    has_night_light: false,
                    is_rotation_locked: false,
                    tiles_windows: false,
                },
                false,
            ),
        };
        let places = system_layout(&content);
        assert_eq!(places.tiles.len(), 3);
        assert!(places.tiles[0].bottom() < places.size.height);
    }
}
