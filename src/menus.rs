//! The calendar and the messages below the panel.

use jiff::{ToSpan, civil::Date};
use rmutter::Texture;
use rtk::{Align, Canvas, Point, Rect, Size, TextStyle, Weight};

use crate::{
    painter::{Cached, Look, Painter, SMALL_TEXT_SIZE, TEXT_SIZE},
    panel::menu_rect,
    scene::Scene,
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

/// Returns where the messages go inside of the open calendar menu.
pub fn message_area(button: Rect, screen_width: f32) -> Rect {
    let places = calendar_layout();
    let menu = menu_rect(button, places.size, screen_width);
    places.list.translated(menu.x, menu.y)
}

#[derive(Default)]
pub struct Menus {
    calendar: Cached<CalendarContent>,
}

/// Returns the Sunday on or before the first day of a month.
fn first_shown_day(month: Date) -> Date {
    let first = month.first_of_month();
    first.saturating_sub(i64::from(first.weekday().to_sunday_zero_offset()).days())
}

pub fn round_button(canvas: &mut Canvas, painter: &mut Painter, symbol: &str, rect: Rect, is_hovered: bool) {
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
            canvas.fill_circle(rect.center(), TODAY_SIZE / 2.0, palette.accent);
            TextStyle::new(TEXT_SIZE, palette.accent_text).weight(Weight::Bold)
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
        (palette.accent, palette.accent_text)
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
