//! Draws the system menu.

use rlibadwaita::Palette;
use rmutter::Texture;
use rtk::{Align, Canvas, Color, Point, Rect, Size, TextStyle, Weight};

use super::{
    BUTTON_SIZE, RADIUS, Slider, SliderLayout, SystemContent, SystemLayout, battery_text,
    layout::{BATTERY_SYMBOL_MARGIN, BATTERY_TEXT_X, ListLayout, arrow_place},
    lists::{List, Row},
    tiles::{Tile, TileSymbol},
};
use crate::{
    painter::{Painter, TEXT_SIZE},
    screenshot::symbols::draw_capture,
    status::Battery,
    targets::{SliderKind, Target},
};

const SYMBOL_SIZE: f32 = 16.0;
const SMALL_TEXT_SIZE: f32 = 12.0;
/// How much of the text color is in the color of a button, below the pointer and otherwise.
const BUTTON_SHARE: f32 = 0.09;
const HOVERED_SHARE: f32 = 0.14;
const ARROW_SHARE: f32 = 0.18;
const HOVERED_ARROW_SHARE: f32 = 0.24;

fn button_color(palette: &Palette, is_hovered: bool) -> Color {
    let share = if is_hovered { HOVERED_SHARE } else { BUTTON_SHARE };
    palette.popover.mix(palette.text, share)
}

fn draw_symbol(canvas: &mut Canvas, painter: &mut Painter, name: &str, center: Point, color: Color) {
    let place = Rect::centered_at(center, Size::new(SYMBOL_SIZE, SYMBOL_SIZE));
    painter.symbol(canvas, name, place, color);
}

pub fn draw_menu(content: &SystemContent, places: &SystemLayout, painter: &mut Painter) -> Texture {
    const SHADE_OPACITY: f32 = 0.4;
    /// The gear of the GNOME settings, which is easier to see when it is installed.
    const SETTINGS_SYMBOL: &str = "org.gnome.Settings-symbolic";
    let hovered = content.hovered;
    let mut canvas = painter.popover(places.size, RADIUS);
    let palette = painter.palette();
    if let Some((battery, place)) = content.battery.zip(places.battery) {
        let is_hovered = hovered == Some(Target::BatteryButton);
        draw_battery(&mut canvas, painter, battery, place, is_hovered);
    }
    for (place, symbol, target) in places.buttons(content) {
        let color = button_color(&palette, hovered == Some(target));
        canvas.fill_circle(place.center(), BUTTON_SIZE / 2.0, color);
        let symbol_place = Rect::centered_at(place.center(), Size::new(SYMBOL_SIZE, SYMBOL_SIZE));
        match target {
            Target::ScreenshotButton => draw_capture(&mut canvas, place.center(), palette.text, color),
            Target::SettingsButton => {
                painter.first_symbol(&mut canvas, &[SETTINGS_SYMBOL, symbol], symbol_place, palette.text);
            }
            _ => painter.symbol(&mut canvas, symbol, symbol_place, palette.text),
        }
    }
    for (slider, place) in content.sliders.iter().zip(&places.sliders) {
        draw_slider(&mut canvas, painter, slider, place, hovered);
    }
    for (tile, place) in content.tiles.iter().zip(&places.tiles) {
        draw_tile(&mut canvas, painter, *place, tile, hovered);
    }
    if let Some((list, places_of_list)) = content.list.as_ref().zip(places.list.as_ref()) {
        let shade = Color::BLACK.with_opacity(SHADE_OPACITY);
        canvas.fill_rounded(Rect::from_size(places.size), RADIUS, shade);
        draw_list(&mut canvas, painter, list, places_of_list, hovered);
    }
    Texture::new(&canvas)
}

fn draw_battery(canvas: &mut Canvas, painter: &mut Painter, battery: Battery, place: Rect, is_hovered: bool) {
    let palette = painter.palette();
    canvas.fill_rounded(place, place.height / 2.0, button_color(&palette, is_hovered));
    let symbol_x = place.x + BATTERY_SYMBOL_MARGIN + SYMBOL_SIZE / 2.0;
    let center = Point::new(symbol_x, place.center().y);
    draw_symbol(canvas, painter, &battery.symbol(), center, palette.text);
    let text_place = Rect::new(place.x + BATTERY_TEXT_X, place.y, place.width, place.height);
    let style = TextStyle::new(TEXT_SIZE, palette.text).weight(Weight::Bold);
    painter.text.draw(canvas, &battery_text(battery), text_place, style);
}

/// Draws the part of a tile that opens its list.
fn draw_arrow(canvas: &mut Canvas, painter: &mut Painter, arrow: Rect, (color, line, ink): (Color, Color, Color)) {
    let radius = arrow.height / 2.0;
    // The left side stays straight because only the right half of this shape shows.
    canvas.fill_rounded(arrow, radius, color);
    canvas.fill(Rect::new(arrow.x, arrow.y, arrow.width - radius, arrow.height), color);
    canvas.fill(Rect::new(arrow.x, arrow.y, 1.0, arrow.height), line);
    draw_symbol(canvas, painter, "go-next-symbolic", arrow.center(), ink);
}

fn draw_tile(canvas: &mut Canvas, painter: &mut Painter, place: Rect, tile: &Tile, hovered: Option<Target>) {
    const SYMBOL_CENTER_X: f32 = 23.0;
    const TEXT_X: f32 = 40.0;
    const TEXT_MARGIN: f32 = 6.0;
    const NAME_CENTER_Y: f32 = 16.5;
    const DETAIL_CENTER_Y: f32 = 33.5;
    const LINE_HEIGHT: f32 = 18.0;
    const LINE_SHARE: f32 = 0.25;
    let palette = painter.palette();
    let is_hovered = hovered == Some(tile.target);
    let (color, ink) = match (tile.is_on, is_hovered) {
        (true, true) => (palette.accent_hover, palette.accent_text),
        (true, false) => (palette.accent, palette.accent_text),
        (false, _) => (button_color(&palette, is_hovered), palette.text),
    };
    canvas.fill_rounded(place, place.height / 2.0, color);
    let mut text_end = place.right() - TEXT_MARGIN;
    if let Some(list) = tile.list {
        let arrow = arrow_place(place);
        let base = if tile.is_on { palette.accent } else { palette.popover };
        let share = if hovered == Some(Target::SubMenu(list)) {
            HOVERED_ARROW_SHARE
        } else {
            ARROW_SHARE
        };
        let colors = (base.mix(ink, share), base.mix(ink, LINE_SHARE), ink);
        draw_arrow(canvas, painter, arrow, colors);
        text_end = arrow.x - TEXT_MARGIN;
    }
    let symbol_center = Point::new(place.x + SYMBOL_CENTER_X, place.center().y);
    match tile.symbol {
        TileSymbol::Named(name) => draw_symbol(canvas, painter, name, symbol_center, ink),
        TileSymbol::HalfCircle => {
            let circle = Rect::centered_at(symbol_center, Size::new(SYMBOL_SIZE, SYMBOL_SIZE));
            canvas.fill_half_circle(circle, ink);
        }
    }
    let text_x = place.x + TEXT_X;
    let line = |center_y: f32| Rect::new(text_x, center_y - LINE_HEIGHT / 2.0, text_end - text_x, LINE_HEIGHT);
    let name_style = TextStyle::new(TEXT_SIZE, ink).weight(Weight::Bold);
    let Some(detail) = &tile.detail else {
        painter
            .text
            .draw(canvas, &tile.name, line(place.center().y), name_style);
        return;
    };
    painter
        .text
        .draw(canvas, &tile.name, line(place.y + NAME_CENTER_Y), name_style);
    let detail_style = TextStyle::new(SMALL_TEXT_SIZE, ink);
    painter
        .text
        .draw(canvas, detail, line(place.y + DETAIL_CENTER_Y), detail_style);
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
    const TRACK_HEIGHT: f32 = 4.0;
    const KNOB_RADIUS: f32 = 8.0;
    const HALO_RADIUS: f32 = 13.0;
    const HALO_OPACITY: f32 = 0.2;
    const KNOB_COLOR: Color = Color::from_rgb(0xe8_e8_e8);
    let palette = painter.palette();
    let is_button_hovered = slider.kind == SliderKind::Volume && hovered == Some(Target::MuteSpeaker);
    let radius = places.button.width / 2.0;
    if is_button_hovered {
        canvas.fill_circle(places.button.center(), radius, button_color(&palette, true));
    }
    draw_symbol(canvas, painter, slider.symbol, places.button.center(), palette.text);
    if let Some((list, arrow)) = slider.list.zip(places.arrow) {
        let color = button_color(&palette, hovered == Some(Target::SubMenu(list)));
        canvas.fill_circle(arrow.center(), radius, color);
        draw_symbol(canvas, painter, "go-next-symbolic", arrow.center(), palette.text);
    }
    let center = places.track.center();
    let line = Rect::centered_at(center, Size::new(places.track.width, TRACK_HEIGHT));
    draw_level(canvas, painter, line, slider.level);
    let knob = Point::new(line.x + line.width * slider.level, center.y);
    if hovered == Some(Target::Slider(slider.kind)) {
        canvas.fill_circle(knob, HALO_RADIUS, palette.text.with_opacity(HALO_OPACITY));
    }
    canvas.fill_circle(knob, KNOB_RADIUS, KNOB_COLOR);
}

fn draw_list(canvas: &mut Canvas, painter: &mut Painter, list: &List, places: &ListLayout, hovered: Option<Target>) {
    const LIST_RADIUS: f32 = 20.0;
    const CIRCLE_CENTER: Point = Point::new(34.0, 33.0);
    const CIRCLE_RADIUS: f32 = 21.0;
    const TITLE_X: f32 = 67.0;
    const TITLE_TEXT_SIZE: f32 = 19.0;
    const TITLE_SYMBOL_SIZE: f32 = 24.0;
    let palette = painter.palette();
    let card = places.card;
    canvas.fill_rounded(card, LIST_RADIUS, button_color(&palette, false));
    let circle = Point::new(card.x + CIRCLE_CENTER.x, card.y + CIRCLE_CENTER.y);
    let (color, ink) = if list.is_on {
        (palette.accent, palette.accent_text)
    } else {
        (palette.popover.mix(palette.text, HOVERED_ARROW_SHARE), palette.text)
    };
    canvas.fill_circle(circle, CIRCLE_RADIUS, color);
    let symbol = Rect::centered_at(circle, Size::new(TITLE_SYMBOL_SIZE, TITLE_SYMBOL_SIZE));
    painter.symbol(canvas, list.symbol, symbol, ink);
    let title_height = CIRCLE_RADIUS * 2.0;
    let title = Rect::new(
        card.x + TITLE_X,
        circle.y - CIRCLE_RADIUS,
        card.width - TITLE_X,
        title_height,
    );
    let title_style = TextStyle::new(TITLE_TEXT_SIZE, palette.text).weight(Weight::Bold);
    painter.text.draw(canvas, list.title, title, title_style);
    for line in &places.lines {
        canvas.fill(*line, palette.popover.mix(palette.text, ARROW_SHARE));
    }
    if let Some((hint, place)) = list.hint.zip(places.hint) {
        let style = TextStyle::new(TEXT_SIZE, palette.dim_text).align(Align::Center);
        painter.text.draw(canvas, hint, place, style);
    }
    for (index, (row, place)) in list.rows.iter().zip(&places.rows).enumerate() {
        draw_row(canvas, painter, row, *place, hovered == Some(Target::ListRow(index)));
    }
}

fn draw_row(canvas: &mut Canvas, painter: &mut Painter, row: &Row, place: Rect, is_hovered: bool) {
    const ROW_RADIUS: f32 = 10.0;
    const TEXT_MARGIN: f32 = 13.0;
    const SYMBOL_SPACING: f32 = 10.0;
    let palette = painter.palette();
    if is_hovered {
        let color = palette.popover.mix(palette.text, ARROW_SHARE);
        canvas.fill_rounded(place, ROW_RADIUS, color);
    }
    let mut x = place.x + TEXT_MARGIN;
    if let Some(symbol) = row.symbol {
        let center = Point::new(x + SYMBOL_SIZE / 2.0, place.center().y);
        draw_symbol(canvas, painter, symbol, center, palette.text);
        x += SYMBOL_SIZE + SYMBOL_SPACING;
    }
    let mark_x = place.right() - TEXT_MARGIN - SYMBOL_SIZE;
    let name = Rect::new(x, place.y, mark_x - SYMBOL_SPACING - x, place.height);
    let style = TextStyle::new(TEXT_SIZE, palette.text);
    painter.text.draw(canvas, &row.name, name, style);
    if row.is_chosen {
        let center = Point::new(mark_x + SYMBOL_SIZE / 2.0, place.center().y);
        draw_symbol(canvas, painter, "object-select-symbolic", center, palette.text);
    }
}
