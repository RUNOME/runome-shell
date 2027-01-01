//! The menu at the right of the panel with volume, brightness, radios and the ways to leave.

mod drawing;
mod layout;
mod lists;
mod tiles;

use rtk::{Rect, Size};

pub use self::{
    drawing::draw_level,
    lists::{List, RowAction, Ways, list, use_device},
    tiles::{Switches, Tile, assistance_tiles, tiles},
};
use self::{
    drawing::draw_menu,
    layout::{SliderLayout, SystemLayout, arrow_place, system_layout},
};
use crate::{
    devices::Devices,
    painter::{Cached, Look, Painter},
    panel::menu_rect,
    scene::Scene,
    status::Battery,
    targets::{SliderKind, SubMenu, Target},
};

const RADIUS: f32 = 35.0;
/// Size of the round buttons at the top.
const BUTTON_SIZE: f32 = 38.0;
/// Width of the part of a tile that opens its list.
const ARROW_WIDTH: f32 = 37.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slider {
    pub kind: SliderKind,
    symbol: &'static str,
    /// How full the slider is, from 0 to 1.
    pub level: f32,
    /// The list behind its arrow, if there is something to choose.
    list: Option<SubMenu>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SystemContent {
    pub look: Look,
    pub battery: Option<Battery>,
    pub hovered: Option<Target>,
    /// Whether there is a row of buttons at the top.
    pub has_buttons: bool,
    pub can_capture: bool,
    pub can_lock: bool,
    pub has_settings: bool,
    pub sliders: Vec<Slider>,
    pub tiles: Vec<Tile>,
    /// The list that is open, which darkens everything else.
    pub list: Option<List>,
}

fn battery_text(battery: Battery) -> String {
    format!("{}%", battery.percent)
}

pub fn slider_name(kind: SliderKind) -> &'static str {
    match kind {
        SliderKind::Volume => "Volume",
        SliderKind::Brightness => "Brightness",
    }
}

/// Lists the sliders for what this computer can change.
pub fn sliders(devices: &Devices) -> Vec<Slider> {
    let sound = devices.sound.state();
    let volume = sound.speaker.map(|speaker| Slider {
        kind: SliderKind::Volume,
        symbol: speaker.symbol(),
        level: if speaker.is_muted { 0.0 } else { speaker.volume.min(1.0) },
        list: (sound.outputs.len() > 1).then_some(SubMenu::Speaker),
    });
    let brightness = devices.brightness.level().map(|level| Slider {
        kind: SliderKind::Brightness,
        symbol: "display-brightness-symbolic",
        level,
        list: None,
    });
    volume.into_iter().chain(brightness).collect()
}

/// Returns the level a slider gets when the pointer is at a position.
pub fn slider_level(track: Rect, x: f32) -> f32 {
    ((x - track.x) / track.width).clamp(0.0, 1.0)
}

#[derive(Default)]
pub struct SystemMenu {
    picture: Cached<SystemContent>,
    /// The list on the screen, whose rows the user presses.
    shown: Option<List>,
}

impl SystemMenu {
    /// Returns what a row of the list on the screen does.
    pub fn action(&self, row: usize) -> Option<&RowAction> {
        Some(&self.shown.as_ref()?.rows.get(row)?.action)
    }

    /// Returns the name of a row of the list on the screen, and whether it is chosen.
    pub fn row(&self, row: usize) -> Option<(&str, bool)> {
        let row = self.shown.as_ref()?.rows.get(row)?;
        Some((&row.name, row.is_chosen))
    }

    fn add_targets(content: &SystemContent, places: &SystemLayout, mut target: impl FnMut(Rect, Target)) {
        if let Some(list) = &places.list {
            for (index, row) in list.rows.iter().enumerate() {
                target(*row, Target::ListRow(index));
            }
            target(list.card, Target::Surface);
            target(Rect::from_size(places.size), Target::CloseSubMenu);
            return;
        }
        if let Some(battery) = places.battery {
            target(battery, Target::BatteryButton);
        }
        for (place, _, button) in places.buttons(content) {
            target(place, button);
        }
        for (slider, place) in content.sliders.iter().zip(&places.sliders) {
            if slider.kind == SliderKind::Volume {
                target(place.button, Target::MuteSpeaker);
            }
            if let Some((list, arrow)) = slider.list.zip(place.arrow) {
                target(arrow, Target::SubMenu(list));
            }
            target(place.track, Target::Slider(slider.kind));
        }
        for (tile, place) in content.tiles.iter().zip(&places.tiles) {
            if let Some(list) = tile.list {
                target(arrow_place(*place), Target::SubMenu(list));
            }
            target(*place, tile.target);
        }
        target(Rect::from_size(places.size), Target::Surface);
    }

    pub fn paint(
        &mut self,
        content: SystemContent,
        button: Rect,
        screen_width: f32,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        self.paint_at(content, |size| menu_rect(button, size, screen_width), painter, scene);
    }

    /// Shows the menu somewhere else than below the panel.
    pub fn paint_at(
        &mut self,
        content: SystemContent,
        place: impl FnOnce(Size) -> Rect,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        let places = system_layout(&content, painter);
        let rect = place(places.size);
        Self::add_targets(&content, &places, |place, target| {
            scene.target(place.translated(rect.x, rect.y), target);
        });
        self.shown.clone_from(&content.list);
        let texture = self
            .picture
            .get(content, |content| draw_menu(content, &places, painter));
        scene.picture(&texture, rect, 1.0);
    }
}

#[cfg(test)]
mod tests {
    use rlibadwaita::{Accent, ColorScheme};

    use super::*;

    fn content(list: Option<List>) -> SystemContent {
        let switches = Switches {
            scheme: ColorScheme::Dark,
            has_night_light: false,
            is_rotation_locked: false,
            tiles_windows: false,
            is_do_not_disturb: false,
        };
        SystemContent {
            look: Look {
                scheme: ColorScheme::Dark,
                accent: Accent::default(),
                scale: 1.0,
            },
            battery: None,
            hovered: None,
            has_buttons: true,
            can_capture: true,
            can_lock: false,
            has_settings: false,
            sliders: Vec::new(),
            tiles: tiles(None, Some(switches)),
            list,
        }
    }

    #[test]
    fn sliders_stop_at_their_ends() {
        let track = Rect::new(100.0, 0.0, 200.0, 32.0);
        assert_eq!(slider_level(track, 0.0), 0.0);
        assert_eq!(slider_level(track, 200.0), 0.5);
        assert_eq!(slider_level(track, 900.0), 1.0);
    }

    #[test]
    fn a_computer_without_devices_still_has_a_menu() {
        let places = system_layout(&content(None), &mut Painter::new());
        assert_eq!(places.tiles.len(), 4);
        assert!(places.tiles[0].bottom() < places.size.height);
    }

    #[test]
    fn an_open_list_moves_what_is_below_and_takes_every_click() {
        let mut painter = Painter::new();
        let closed = system_layout(&content(None), &mut painter);
        let open = content(list(SubMenu::Leave, None, Ways::All, false));
        let places = system_layout(&open, &mut painter);
        let card = places.list.as_ref().expect("the list is open").card;
        assert!(card.bottom() < places.tiles[0].y);
        assert!(places.size.height > closed.size.height + card.height);
        let mut targets = Vec::new();
        SystemMenu::add_targets(&open, &places, |_, target| targets.push(target));
        assert_eq!(targets[0], Target::ListRow(0));
        assert!(!targets.contains(&Target::DarkStyle));
        assert_eq!(targets.last(), Some(&Target::CloseSubMenu));
    }
}
