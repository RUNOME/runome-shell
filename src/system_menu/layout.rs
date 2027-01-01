//! Where the parts of the system menu go.

use rtk::{Rect, Size, TextStyle, Weight};

use super::{ARROW_WIDTH, BUTTON_SIZE, SystemContent, battery_text, lists::List};
use crate::{
    painter::{Painter, TEXT_SIZE},
    targets::{SliderKind, SubMenu, Target},
};

const WIDTH: f32 = 402.0;
const PADDING: f32 = 19.0;
const SPACING: f32 = 12.0;
const TILE_HEIGHT: f32 = 48.0;
const TILE_COLUMNS: usize = 2;
const SLIDER_HEIGHT: f32 = 28.0;
/// Space between the end of a slider and the edge of what is below it.
const SLIDER_MARGIN: f32 = 6.0;
const ROW_HEIGHT: f32 = 36.0;
pub const BATTERY_SYMBOL_MARGIN: f32 = 15.0;
pub const BATTERY_TEXT_X: f32 = 40.0;
const BATTERY_END_MARGIN: f32 = 13.0;

pub struct SliderLayout {
    pub button: Rect,
    pub track: Rect,
    /// The button that opens the list of devices.
    pub arrow: Option<Rect>,
}

pub struct ListLayout {
    pub card: Rect,
    pub hint: Option<Rect>,
    pub rows: Vec<Rect>,
    /// The lines between groups of rows.
    pub lines: Vec<Rect>,
}

pub struct SystemLayout {
    pub size: Size,
    pub battery: Option<Rect>,
    screenshot: Rect,
    settings: Rect,
    lock: Rect,
    power: Rect,
    pub sliders: Vec<SliderLayout>,
    pub tiles: Vec<Rect>,
    pub list: Option<ListLayout>,
}

impl SystemLayout {
    /// Lists the round buttons at the top that are shown, with their symbols.
    pub fn buttons(&self, content: &SystemContent) -> Vec<(Rect, &'static str, Target)> {
        if !content.has_buttons {
            return Vec::new();
        }
        let mut buttons = vec![(self.power, "system-shutdown-symbolic", Target::SubMenu(SubMenu::Leave))];
        if content.can_capture {
            let symbol = "applets-screenshooter-symbolic";
            buttons.push((self.screenshot, symbol, Target::ScreenshotButton));
        }
        if content.has_settings {
            buttons.push((self.settings, "emblem-system-symbolic", Target::SettingsButton));
        }
        if content.can_lock {
            buttons.push((self.lock, "system-lock-screen-symbolic", Target::LockButton));
        }
        buttons
    }
}

fn list_layout(list: &List, top: f32) -> ListLayout {
    const HEADER_HEIGHT: f32 = 76.0;
    const LINE_MARGIN: f32 = 24.0;
    const LINE_SPACE: f32 = 10.0;
    const ROW_MARGIN: f32 = 12.0;
    const BOTTOM: f32 = 13.0;
    let width = WIDTH - PADDING * 2.0;
    let line = |y: f32| Rect::new(PADDING + LINE_MARGIN, y, width - LINE_MARGIN * 2.0, 1.0);
    let row = |y: f32| Rect::new(PADDING + ROW_MARGIN, y, width - ROW_MARGIN * 2.0, ROW_HEIGHT);
    let mut y = top + HEADER_HEIGHT;
    let mut lines = vec![line(y)];
    y += LINE_SPACE;
    let hint = list.hint.map(|_| row(y));
    if hint.is_some() {
        y += ROW_HEIGHT;
    }
    let mut rows = Vec::new();
    for (index, shown) in list.rows.iter().enumerate() {
        let has_line = shown.is_apart && (index > 0 || hint.is_some());
        if has_line {
            lines.push(line(y + LINE_SPACE / 2.0));
            y += LINE_SPACE;
        }
        rows.push(row(y));
        y += ROW_HEIGHT;
    }
    ListLayout {
        card: Rect::new(PADDING, top, width, y + BOTTOM - top),
        hint,
        rows,
        lines,
    }
}

pub fn system_layout(content: &SystemContent, painter: &mut Painter) -> SystemLayout {
    let width = WIDTH - PADDING * 2.0;
    let right = PADDING + width;
    let mut list = None;
    // Opens the list below the row that ends here if its button is in there, and returns where the next row starts.
    let mut below = |bottom: f32, kinds: &[SubMenu]| {
        let next = bottom + SPACING;
        let Some(open) = content.list.as_ref().filter(|open| kinds.contains(&open.kind)) else {
            return next;
        };
        let places = list_layout(open, next);
        let end = places.card.bottom() + SPACING;
        list = Some(places);
        end
    };
    let round = |x: f32| Rect::new(x, PADDING, BUTTON_SIZE, BUTTON_SIZE);
    let step = BUTTON_SIZE + SPACING;
    let battery = content.battery.map(|battery| {
        let style = TextStyle::new(TEXT_SIZE, painter.palette().text).weight(Weight::Bold);
        let text_width = painter.text.measure(&battery_text(battery), style).width.ceil();
        let battery_width = BATTERY_TEXT_X + text_width + BATTERY_END_MARGIN;
        Rect::new(PADDING, PADDING, battery_width, BUTTON_SIZE)
    });
    let power = round(right - BUTTON_SIZE);
    let lock = round(power.x - step);
    let last = if content.can_lock { lock } else { power };
    // Without a battery the first buttons take its place.
    let (screenshot, settings) = match battery {
        Some(_) if content.has_settings => (round(last.x - step * 2.0), round(last.x - step)),
        Some(_) => (round(last.x - step), Rect::default()),
        None => (round(PADDING), round(PADDING + step)),
    };
    let mut y = if content.has_buttons {
        below(power.bottom(), &[SubMenu::Leave])
    } else {
        PADDING
    };
    let mut sliders = Vec::new();
    for slider in &content.sliders {
        let button = Rect::new(PADDING, y, SLIDER_HEIGHT, SLIDER_HEIGHT);
        let arrow = slider
            .list
            .map(|_| Rect::new(right - SLIDER_HEIGHT, y, SLIDER_HEIGHT, SLIDER_HEIGHT));
        let track_x = button.right() + SPACING;
        let track_end = arrow.map_or(right - SLIDER_MARGIN, |arrow| arrow.x - SPACING);
        sliders.push(SliderLayout {
            button,
            track: Rect::new(track_x, y, track_end - track_x, SLIDER_HEIGHT),
            arrow,
        });
        let kinds: &[SubMenu] = match slider.kind {
            SliderKind::Volume => &[SubMenu::Speaker],
            SliderKind::Brightness => &[],
        };
        y = below(button.bottom(), kinds);
    }
    let tile_width = (width - SPACING) / TILE_COLUMNS as f32;
    let mut tiles = Vec::new();
    for row in content.tiles.chunks(TILE_COLUMNS) {
        for column in 0..row.len() {
            let x = PADDING + column as f32 * (tile_width + SPACING);
            tiles.push(Rect::new(x, y, tile_width, TILE_HEIGHT));
        }
        let kinds: Vec<SubMenu> = row.iter().filter_map(|tile| tile.list).collect();
        y = below(y + TILE_HEIGHT, &kinds);
    }
    SystemLayout {
        size: Size::new(WIDTH, y - SPACING + PADDING),
        battery,
        screenshot,
        settings,
        lock,
        power,
        sliders,
        tiles,
        list,
    }
}

/// Returns the part of a tile with the arrow.
pub fn arrow_place(tile: Rect) -> Rect {
    Rect::new(tile.right() - ARROW_WIDTH, tile.y, ARROW_WIDTH, tile.height)
}
