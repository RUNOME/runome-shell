//! The calendar and the system menu below the panel.

use jiff::{ToSpan, civil::Date};
use rlibadwaita::ColorScheme;
use rmutter::Texture;
use rtk::{Align, Canvas, Point, Rect, Size, TextStyle, Weight};

use crate::{
    painter::{Cached, Look, Painter, SMALL_TEXT_SIZE, TEXT_SIZE},
    panel::menu_rect,
    scene::Scene,
    session::Ending,
    status::Status,
    targets::Target,
};

/// Size of the full date compared with normal text.
const DATE_TEXT_SCALE: f32 = 1.3;
const PADDING: f32 = 16.0;
const RADIUS: f32 = 24.0;
const DAYS_PER_WEEK: i64 = 7;
const WEEKS_SHOWN: i64 = 6;
const DAY_SIZE: f32 = 40.0;
const TODAY_SIZE: f32 = 34.0;
const HEADING_HEIGHT: f32 = 64.0;
const ROW_HEIGHT: f32 = 36.0;
const BUTTON_SIZE: f32 = 32.0;
const SYMBOL_SIZE: f32 = 16.0;
/// Width of the messages next to the calendar.
const LIST_WIDTH: f32 = 380.0;
const SWITCH_SIZE: Size = Size::new(44.0, 24.0);
const CLEAR_WIDTH: f32 = 80.0;
const WEEKDAYS: [&str; 7] = ["S", "M", "T", "W", "T", "F", "S"];
const TILE_HEIGHT: f32 = 48.0;
const SYSTEM_WIDTH: f32 = 320.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    Calendar,
    System,
}

impl Menu {
    pub fn button(self) -> Target {
        match self {
            Menu::Calendar => Target::Clock,
            Menu::System => Target::SystemMenu,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CalendarContent {
    pub look: Look,
    pub today: Date,
    /// Any day of the month in view.
    pub month: Date,
    pub hovered: Option<Target>,
    pub has_messages: bool,
    pub is_do_not_disturb: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SystemContent {
    pub look: Look,
    pub status: Status,
    pub hovered: Option<Target>,
    /// The ways to leave, which are empty until the user asks for them.
    pub power_items: &'static [Target],
    pub can_lock: bool,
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

/// Returns where the messages go inside of the open calendar menu.
pub fn message_area(button: Rect, screen_width: f32) -> Rect {
    let places = calendar_layout();
    let menu = menu_rect(button, places.size, screen_width);
    places.list.translated(menu.x, menu.y)
}

#[derive(Default)]
pub struct Menus {
    calendar: Cached<CalendarContent>,
    system: Cached<SystemContent>,
}

/// The picture on a tile.
#[derive(Clone, Copy)]
enum TileSymbol {
    Named(&'static str),
    /// A circle that is filled on one side, for light and dark.
    HalfCircle,
}

/// Returns the Sunday on or before the first day of a month.
fn first_shown_day(month: Date) -> Date {
    let first = month.first_of_month();
    first.saturating_sub(i64::from(first.weekday().to_sunday_zero_offset()).days())
}

fn round_button(canvas: &mut Canvas, painter: &mut Painter, symbol: &str, rect: Rect, is_hovered: bool) {
    let palette = painter.palette();
    let background = if is_hovered {
        palette.control_hover
    } else {
        palette.control
    };
    canvas.fill_rounded(rect, rect.height / 2.0, background);
    let symbol_rect = Rect::centered_at(rect.center(), Size::new(SYMBOL_SIZE, SYMBOL_SIZE));
    painter.symbol(canvas, symbol, symbol_rect, palette.text);
}

struct CalendarLayout {
    size: Size,
    previous: Rect,
    next: Rect,
    title: Rect,
    days: Rect,
    /// The area for messages.
    list: Rect,
    do_not_disturb: Rect,
    clear: Rect,
}

fn calendar_layout() -> CalendarLayout {
    let width = DAY_SIZE * DAYS_PER_WEEK as f32;
    let top = PADDING + HEADING_HEIGHT;
    let left = PADDING + LIST_WIDTH + PADDING * 2.0;
    let button = |x: f32| Rect::new(x, top + (ROW_HEIGHT - BUTTON_SIZE) / 2.0, BUTTON_SIZE, BUTTON_SIZE);
    // One more row holds the names of the days.
    let days_height = DAY_SIZE * (WEEKS_SHOWN + 1) as f32;
    let height = top + ROW_HEIGHT + days_height + PADDING;
    let footer_y = height - PADDING - ROW_HEIGHT;
    CalendarLayout {
        size: Size::new(left + width + PADDING, height),
        previous: button(left),
        next: button(left + width - BUTTON_SIZE),
        title: Rect::new(left, top, width, ROW_HEIGHT),
        days: Rect::new(left, top + ROW_HEIGHT, width, days_height),
        list: Rect::new(PADDING, PADDING, LIST_WIDTH, footer_y - PADDING * 2.0),
        do_not_disturb: Rect::new(PADDING, footer_y, LIST_WIDTH - CLEAR_WIDTH - PADDING, ROW_HEIGHT),
        clear: Rect::new(PADDING + LIST_WIDTH - CLEAR_WIDTH, footer_y, CLEAR_WIDTH, ROW_HEIGHT),
    }
}

fn draw_calendar(content: &CalendarContent, places: &CalendarLayout, painter: &mut Painter) -> Texture {
    let palette = painter.palette();
    let mut canvas = painter.popover(places.size, RADIUS);
    let normal = TextStyle::new(TEXT_SIZE, palette.text);
    draw_message_area(&mut canvas, content, places, painter);
    let heading = Rect::new(places.title.x, PADDING, places.title.width, HEADING_HEIGHT / 2.0 - 4.0);
    let weekday = content.today.strftime("%A").to_string();
    let date = content.today.strftime("%B %-d, %Y").to_string();
    let dim = TextStyle::new(TEXT_SIZE, palette.dim_text);
    painter.text.draw(&mut canvas, &weekday, heading, dim);
    let large = normal.weight(Weight::Heavy);
    let large = TextStyle {
        size: TEXT_SIZE * DATE_TEXT_SCALE,
        ..large
    };
    painter
        .text
        .draw(&mut canvas, &date, heading.translated(0.0, heading.height), large);

    let hovers = |target| content.hovered == Some(target);
    let buttons = [
        ("go-previous-symbolic", places.previous, Target::PreviousMonth),
        ("go-next-symbolic", places.next, Target::NextMonth),
    ];
    for (symbol, rect, target) in buttons {
        round_button(&mut canvas, painter, symbol, rect, hovers(target));
    }
    let title = content.month.strftime("%B %Y").to_string();
    let title_style = normal.weight(Weight::Bold).align(Align::Center);
    painter.text.draw(&mut canvas, &title, places.title, title_style);

    let cell = |column: usize, row: usize| {
        Rect::new(
            places.days.x + column as f32 * DAY_SIZE,
            places.days.y + row as f32 * DAY_SIZE,
            DAY_SIZE,
            DAY_SIZE,
        )
    };
    let small = TextStyle::new(SMALL_TEXT_SIZE, palette.dim_text).align(Align::Center);
    for (column, name) in WEEKDAYS.iter().enumerate() {
        painter.text.draw(&mut canvas, name, cell(column, 0), small);
    }
    let first = first_shown_day(content.month);
    for offset in 0..DAYS_PER_WEEK * WEEKS_SHOWN {
        let day = first.saturating_add(offset.days());
        let rect = cell((offset % DAYS_PER_WEEK) as usize, (offset / DAYS_PER_WEEK) as usize + 1);
        let style = if day == content.today {
            canvas.fill_circle(rect.center(), TODAY_SIZE / 2.0, palette.text);
            TextStyle::new(TEXT_SIZE, palette.popover).weight(Weight::Bold)
        } else if day.month() == content.month.month() {
            normal
        } else {
            dim
        };
        painter
            .text
            .draw(&mut canvas, &day.day().to_string(), rect, style.align(Align::Center));
    }
    Texture::new(&canvas)
}

/// Draws a switch that is filled when it is on.
fn draw_switch(canvas: &mut Canvas, painter: &Painter, rect: Rect, is_on: bool) {
    const KNOB_MARGIN: f32 = 3.0;
    let palette = painter.palette();
    let (background, knob) = if is_on {
        (palette.text, palette.popover)
    } else {
        (palette.control_hover, palette.text)
    };
    let radius = rect.height / 2.0;
    canvas.fill_rounded(rect, radius, background);
    let x = if is_on { rect.right() - radius } else { rect.x + radius };
    canvas.fill_circle(Point::new(x, rect.center().y), radius - KNOB_MARGIN, knob);
}

/// Draws everything around the messages.
fn draw_message_area(canvas: &mut Canvas, content: &CalendarContent, places: &CalendarLayout, painter: &mut Painter) {
    let palette = painter.palette();
    let line_x = places.list.right() + PADDING;
    let line = Rect::new(line_x, PADDING, 1.0, places.size.height - PADDING * 2.0);
    canvas.fill(line, palette.popover_border);
    if !content.has_messages {
        let style = TextStyle::new(TEXT_SIZE, palette.dim_text).align(Align::Center);
        painter.text.draw(canvas, "No Notifications", places.list, style);
    }
    let row = places.do_not_disturb;
    let normal = TextStyle::new(TEXT_SIZE, palette.text);
    painter.text.draw(canvas, "Do Not Disturb", row, normal);
    let switch_y = row.center().y - SWITCH_SIZE.height / 2.0;
    let switch_x = row.right() - SWITCH_SIZE.width;
    let switch = Rect::new(switch_x, switch_y, SWITCH_SIZE.width, SWITCH_SIZE.height);
    draw_switch(canvas, painter, switch, content.is_do_not_disturb);
    if content.has_messages {
        let color = if content.hovered == Some(Target::ClearNotifications) {
            palette.control_hover
        } else {
            palette.control
        };
        canvas.fill_rounded(places.clear, places.clear.height / 2.0, color);
        let style = normal.weight(Weight::Bold).align(Align::Center);
        painter.text.draw(canvas, "Clear", places.clear, style);
    }
}

struct SystemLayout {
    size: Size,
    battery: Rect,
    power: Rect,
    lock: Rect,
    /// The area behind the ways to leave.
    power_list: Rect,
    dark_style: Rect,
    network: Rect,
}

fn system_layout(power_item_count: usize) -> SystemLayout {
    const TILE_SPACING: f32 = 12.0;
    let width = SYSTEM_WIDTH - PADDING * 2.0;
    let tile_width = (width - TILE_SPACING) / 2.0;
    let list_y = PADDING + BUTTON_SIZE + PADDING;
    let list_height = power_item_count as f32 * ROW_HEIGHT;
    let tile_y = if power_item_count == 0 {
        list_y
    } else {
        list_y + list_height + PADDING
    };
    SystemLayout {
        size: Size::new(SYSTEM_WIDTH, tile_y + TILE_HEIGHT + PADDING),
        battery: Rect::new(PADDING, PADDING, width / 2.0, BUTTON_SIZE),
        power_list: Rect::new(PADDING, list_y, width, list_height),
        lock: Rect::new(
            PADDING + width - BUTTON_SIZE * 2.0 - TILE_SPACING,
            PADDING,
            BUTTON_SIZE,
            BUTTON_SIZE,
        ),
        power: Rect::new(PADDING + width - BUTTON_SIZE, PADDING, BUTTON_SIZE, BUTTON_SIZE),
        network: Rect::new(PADDING, tile_y, tile_width, TILE_HEIGHT),
        dark_style: Rect::new(PADDING + tile_width + TILE_SPACING, tile_y, tile_width, TILE_HEIGHT),
    }
}

fn draw_tile(canvas: &mut Canvas, painter: &mut Painter, rect: Rect, symbol: TileSymbol, name: &str, is_on: bool) {
    const SYMBOL_MARGIN: f32 = 16.0;
    const NAME_MARGIN: f32 = 10.0;
    let palette = painter.palette();
    // A tile that is on swaps the colors of text and menu.
    let (background, ink) = if is_on {
        (palette.text, palette.popover)
    } else {
        (palette.control, palette.text)
    };
    canvas.fill_rounded(rect, rect.height / 2.0, background);
    let symbol_y = rect.center().y - SYMBOL_SIZE / 2.0;
    let symbol_rect = Rect::new(rect.x + SYMBOL_MARGIN, symbol_y, SYMBOL_SIZE, SYMBOL_SIZE);
    match symbol {
        TileSymbol::Named(name) => painter.symbol(canvas, name, symbol_rect, ink),
        TileSymbol::HalfCircle => canvas.fill_half_circle(symbol_rect, ink),
    }
    let name_x = symbol_rect.right() + NAME_MARGIN;
    let name_rect = Rect::new(name_x, rect.y, rect.right() - NAME_MARGIN - name_x, rect.height);
    let style = TextStyle::new(TEXT_SIZE, ink).weight(Weight::Bold);
    painter.text.draw(canvas, name, name_rect, style);
}

fn draw_system(content: &SystemContent, places: &SystemLayout, painter: &mut Painter) -> Texture {
    let palette = painter.palette();
    let mut canvas = painter.popover(places.size, RADIUS);
    if let Some(battery) = content.status.battery {
        let symbol_y = places.battery.center().y - SYMBOL_SIZE / 2.0;
        let symbol = Rect::new(places.battery.x, symbol_y, SYMBOL_SIZE, SYMBOL_SIZE);
        painter.symbol(&mut canvas, &battery.symbol(), symbol, palette.text);
        let text = Rect::new(
            symbol.right() + 8.0,
            places.battery.y,
            places.battery.width,
            BUTTON_SIZE,
        );
        let style = TextStyle::new(TEXT_SIZE, palette.text);
        painter
            .text
            .draw(&mut canvas, &format!("{}%", battery.percent), text, style);
    }
    let is_hovered = content.hovered == Some(Target::PowerButton) || !content.power_items.is_empty();
    round_button(
        &mut canvas,
        painter,
        "system-shutdown-symbolic",
        places.power,
        is_hovered,
    );
    if content.can_lock {
        let is_hovered = content.hovered == Some(Target::LockButton);
        round_button(
            &mut canvas,
            painter,
            "system-lock-screen-symbolic",
            places.lock,
            is_hovered,
        );
    }
    draw_power_list(&mut canvas, painter, content, places.power_list);
    let is_online = content.status.network != crate::status::Network::Offline;
    let network_name = match content.status.network {
        crate::status::Network::Wired => "Wired",
        crate::status::Network::Wireless => "Wi-Fi",
        crate::status::Network::Offline => "Offline",
    };
    let network_symbol = TileSymbol::Named(content.status.network.symbol());
    draw_tile(
        &mut canvas,
        painter,
        places.network,
        network_symbol,
        network_name,
        is_online,
    );
    let is_dark = content.look.scheme == ColorScheme::Dark;
    let dark_symbol = TileSymbol::HalfCircle;
    draw_tile(
        &mut canvas,
        painter,
        places.dark_style,
        dark_symbol,
        "Dark Style",
        is_dark,
    );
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

impl Menus {
    pub fn paint_calendar(
        &mut self,
        content: CalendarContent,
        button: Rect,
        screen_width: f32,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        let places = calendar_layout();
        let rect = menu_rect(button, places.size, screen_width);
        let texture = self
            .calendar
            .get(content, |content| draw_calendar(content, &places, painter));
        if content.has_messages {
            scene.target(places.clear.translated(rect.x, rect.y), Target::ClearNotifications);
        }
        scene.target(places.do_not_disturb.translated(rect.x, rect.y), Target::DoNotDisturb);
        scene.picture(&texture, rect, 1.0);
        scene.target(places.previous.translated(rect.x, rect.y), Target::PreviousMonth);
        scene.target(places.next.translated(rect.x, rect.y), Target::NextMonth);
        scene.target(rect, Target::Surface);
    }

    pub fn paint_system(
        &mut self,
        content: SystemContent,
        button: Rect,
        screen_width: f32,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        let places = system_layout(content.power_items.len());
        let (power_items, can_lock) = (content.power_items, content.can_lock);
        let rect = menu_rect(button, places.size, screen_width);
        let texture = self
            .system
            .get(content, |content| draw_system(content, &places, painter));
        scene.picture(&texture, rect, 1.0);
        scene.target(places.power.translated(rect.x, rect.y), Target::PowerButton);
        if can_lock {
            scene.target(places.lock.translated(rect.x, rect.y), Target::LockButton);
        }
        for (index, item) in power_items.iter().enumerate() {
            let row = power_row(places.power_list, index);
            scene.target(row.translated(rect.x, rect.y), *item);
        }
        scene.target(places.dark_style.translated(rect.x, rect.y), Target::DarkStyle);
        scene.target(rect, Target::Surface);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    #[test]
    fn the_calendar_starts_on_a_sunday() {
        assert_eq!(first_shown_day(date(2026, 12, 29)), date(2026, 11, 29));
        assert_eq!(first_shown_day(date(2026, 2, 14)), date(2026, 2, 1));
    }

    #[test]
    fn six_weeks_cover_every_month() {
        for month in 1..=12 {
            let day = date(2027, month, 1);
            let last_shown = first_shown_day(day).saturating_add((DAYS_PER_WEEK * WEEKS_SHOWN - 1).days());
            assert!(last_shown >= day.last_of_month());
        }
    }
}
