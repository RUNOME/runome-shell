//! The calendar and the messages below the panel.

use jiff::{ToSpan, civil::Date};
use rmutter::Texture;
use rtk::{Align, Canvas, Point, Rect, Size, TextStyle, Weight};

use crate::{
    calendar_cards::CardsContent,
    painter::{Cached, Look, Painter, TEXT_SIZE},
    panel::menu_rect,
    scene::Scene,
    targets::Target,
};

const RADIUS: f32 = 30.0;
const DAYS_PER_WEEK: i64 = 7;
const WEEKS_SHOWN: i64 = 6;
/// How many days the calendar shows at once, some of them of the months around.
pub const DAYS_SHOWN: i64 = DAYS_PER_WEEK * WEEKS_SHOWN;
const DAY_SIZE: f32 = 40.0;
/// Height of the row with the letters of the days.
const DAY_NAMES_HEIGHT: f32 = 34.0;
/// How much of the text color is in the color of a button, below the pointer and otherwise.
const BUTTON_SHARE: f32 = 0.09;
const HOVERED_SHARE: f32 = 0.16;
/// How much of the text color is in the text for less important things.
const DIM_SHARE: f32 = 0.49;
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

#[derive(Clone, Debug, PartialEq)]
pub struct CalendarContent {
    pub look: Look,
    pub today: Date,
    /// Any day of the month in view.
    pub month: Date,
    /// The day whose events are shown.
    pub selected: Date,
    /// Whether something happens on each day in view.
    pub busy_days: Vec<bool>,
    pub cards: CardsContent,
    /// The room below the panel.
    pub room_height: f32,
    pub hovered: Option<Target>,
    pub has_messages: bool,
}

impl CalendarContent {
    fn layout(&self) -> CalendarLayout {
        let room = self.room_height - calendar_layout(0.0).size.height;
        calendar_layout(self.cards.height(room))
    }
}

/// Returns where the messages go inside of the open calendar menu.
pub fn message_area(content: &CalendarContent, button: Rect, screen_width: f32) -> Rect {
    let places = content.layout();
    let menu = menu_rect(button, places.size, screen_width);
    places.list.translated(menu.x, menu.y)
}

#[derive(Default)]
pub struct Menus {
    calendar: Cached<CalendarContent>,
}

/// Returns the Sunday on or before the first day of a month.
pub fn first_shown_day(month: Date) -> Date {
    let first = month.first_of_month();
    first.saturating_sub(i64::from(first.weekday().to_sunday_zero_offset()).days())
}

struct CalendarLayout {
    size: Size,
    /// The date of today.
    today: Rect,
    previous: Rect,
    next: Rect,
    title: Rect,
    days: Rect,
    /// The cards with events, clocks and the weather.
    cards: Rect,
    /// The area for messages.
    list: Rect,
    line: Rect,
    clear: Rect,
}

fn calendar_layout(cards_height: f32) -> CalendarLayout {
    const LIST_MARGIN: f32 = 11.0;
    const LIST_TOP: f32 = 12.0;
    const LIST_WIDTH: f32 = 413.0;
    const LINE_X: f32 = 442.0;
    const LINE_MARGIN: f32 = 11.0;
    const LEFT: f32 = 458.0;
    const RIGHT_MARGIN: f32 = 16.0;
    const HEADING_TOP: f32 = 14.0;
    const HEADING_HEIGHT: f32 = 66.0;
    const TITLE_Y: f32 = 109.0;
    const BUTTON_SIZE: f32 = 32.0;
    const DAYS_TOP: f32 = 124.0;
    const CARDS_GAP: f32 = 8.0;
    const BOTTOM: f32 = 8.0;
    const CLEAR_X: f32 = 23.0;
    const CLEAR_SIZE: Size = Size::new(87.0, 28.0);
    const CLEAR_BOTTOM: f32 = 20.0;
    let width = DAY_SIZE * DAYS_PER_WEEK as f32;
    let days_height = DAY_NAMES_HEIGHT + DAY_SIZE * WEEKS_SHOWN as f32;
    let days = Rect::new(LEFT, DAYS_TOP, width, days_height);
    let cards = Rect::new(LEFT, days.bottom() + CARDS_GAP, width, cards_height);
    let size = Size::new(LEFT + width + RIGHT_MARGIN, cards.bottom() + BOTTOM);
    let button = |x: f32| Rect::centered_at(Point::new(x, TITLE_Y), Size::new(BUTTON_SIZE, BUTTON_SIZE));
    let clear_y = size.height - CLEAR_BOTTOM - CLEAR_SIZE.height;
    CalendarLayout {
        today: Rect::new(LEFT, HEADING_TOP, width, HEADING_HEIGHT),
        previous: button(LEFT + DAY_SIZE / 2.0),
        next: button(LEFT + width - DAY_SIZE / 2.0),
        title: Rect::new(LEFT, TITLE_Y - BUTTON_SIZE / 2.0, width, BUTTON_SIZE),
        days,
        cards,
        list: Rect::new(LIST_MARGIN, LIST_TOP, LIST_WIDTH, clear_y - LIST_TOP * 2.0),
        line: Rect::new(LINE_X, LINE_MARGIN, 1.0, size.height - LINE_MARGIN * 2.0),
        clear: Rect::new(CLEAR_X, clear_y, CLEAR_SIZE.width, CLEAR_SIZE.height),
        size,
    }
}

fn draw_calendar(content: &CalendarContent, places: &CalendarLayout, painter: &mut Painter) -> Texture {
    const SYMBOL_SIZE: f32 = 16.0;
    let palette = painter.palette();
    let mut canvas = painter.popover(places.size, RADIUS);
    draw_message_area(&mut canvas, content, places, painter);
    draw_heading(&mut canvas, content, places.today, painter);
    let buttons = [
        ("pan-start-symbolic", places.previous, Target::PreviousMonth),
        ("pan-end-symbolic", places.next, Target::NextMonth),
    ];
    for (symbol, place, target) in buttons {
        if content.hovered == Some(target) {
            let color = palette.popover.mix(palette.text, BUTTON_SHARE);
            canvas.fill_circle(place.center(), place.width / 2.0, color);
        }
        let symbol_place = Rect::centered_at(place.center(), Size::new(SYMBOL_SIZE, SYMBOL_SIZE));
        painter.symbol(&mut canvas, symbol, symbol_place, palette.text);
    }
    // The year is only said when it is not this one.
    let format = if content.month.year() == content.today.year() {
        "%B"
    } else {
        "%B %Y"
    };
    let title = content.month.strftime(format).to_string();
    let title_style = TextStyle::new(TEXT_SIZE, palette.text)
        .weight(Weight::Bold)
        .align(Align::Center);
    painter.text.draw(&mut canvas, &title, places.title, title_style);
    draw_days(&mut canvas, content, places.days, painter);
    content.cards.draw(&mut canvas, places.cards, content.hovered, painter);
    Texture::new(&canvas)
}

/// Draws the date of today.
fn draw_heading(canvas: &mut Canvas, content: &CalendarContent, place: Rect, painter: &mut Painter) {
    const MARGIN: f32 = 10.0;
    const WEEKDAY_CENTER: f32 = 22.0;
    const DATE_CENTER: f32 = 43.0;
    const LINE_HEIGHT: f32 = 26.0;
    const DATE_TEXT_SIZE: f32 = 20.0;
    const RADIUS: f32 = 12.0;
    let palette = painter.palette();
    if content.hovered == Some(Target::Today) {
        canvas.fill_rounded(place, RADIUS, palette.popover.mix(palette.text, BUTTON_SHARE));
    }
    let color = palette.popover.mix(palette.text, DIM_SHARE);
    let line = |center: f32| {
        let y = place.y + center - LINE_HEIGHT / 2.0;
        Rect::new(place.x + MARGIN, y, place.width - MARGIN * 2.0, LINE_HEIGHT)
    };
    let style = TextStyle::new(TEXT_SIZE, color).weight(Weight::Bold);
    let weekday = content.today.strftime("%A").to_string();
    painter.text.draw(canvas, &weekday, line(WEEKDAY_CENTER), style);
    let date = content.today.strftime("%B %-d %Y").to_string();
    let date_style = TextStyle {
        size: DATE_TEXT_SIZE,
        ..style.weight(Weight::Heavy)
    };
    painter.text.draw(canvas, &date, line(DATE_CENTER), date_style);
}

/// Returns the place of a day, counted from the first one in view.
fn day_place(days: Rect, offset: i64) -> Rect {
    let (column, row) = (offset % DAYS_PER_WEEK, offset / DAYS_PER_WEEK);
    let y = days.y + DAY_NAMES_HEIGHT + row as f32 * DAY_SIZE;
    Rect::new(days.x + column as f32 * DAY_SIZE, y, DAY_SIZE, DAY_SIZE)
}

fn draw_days(canvas: &mut Canvas, content: &CalendarContent, place: Rect, painter: &mut Painter) {
    const DAY_TEXT_SIZE: f32 = 12.6;
    const NAME_TEXT_SIZE: f32 = 12.0;
    const DAY_RADIUS: f32 = 18.0;
    const DOT_RADIUS: f32 = 2.0;
    const DOT_OFFSET: f32 = 11.0;
    const LAST_COLUMN: i64 = DAYS_PER_WEEK - 1;
    let palette = painter.palette();
    let dim = palette.popover.mix(palette.text, DIM_SHARE);
    let name_style = TextStyle::new(NAME_TEXT_SIZE, dim)
        .weight(Weight::Bold)
        .align(Align::Center);
    for (column, name) in (0..).zip(WEEKDAYS) {
        let place = Rect::new(place.x + column as f32 * DAY_SIZE, place.y, DAY_SIZE, DAY_NAMES_HEIGHT);
        painter.text.draw(canvas, name, place, name_style);
    }
    let first = first_shown_day(content.month);
    for offset in 0..DAYS_SHOWN {
        let day = first.saturating_add(offset.days());
        let column = offset % DAYS_PER_WEEK;
        let place = day_place(place, offset);
        if day == content.selected || content.hovered == Some(Target::CalendarDay(offset)) {
            canvas.fill_circle(
                place.center(),
                DAY_RADIUS,
                palette.popover.mix(palette.text, HOVERED_SHARE),
            );
        }
        let is_weekend = column == 0 || column == LAST_COLUMN;
        let (color, weight) = if day == content.today {
            canvas.fill_circle(place.center(), DAY_RADIUS, palette.accent);
            (palette.accent_text, Weight::Bold)
        } else if day.month() != content.month.month() {
            (dim, Weight::Regular)
        } else if is_weekend {
            (dim, Weight::Bold)
        } else {
            (palette.text, Weight::Bold)
        };
        let style = TextStyle::new(DAY_TEXT_SIZE, color).weight(weight).align(Align::Center);
        painter
            .text
            .draw(canvas, &day.strftime("%-d").to_string(), place, style);
        if usize::try_from(offset).is_ok_and(|offset| content.busy_days.get(offset) == Some(&true)) {
            let center = Point::new(place.center().x, place.center().y + DOT_OFFSET);
            canvas.fill_circle(center, DOT_RADIUS, color);
        }
    }
}

/// Draws everything around the messages.
fn draw_message_area(canvas: &mut Canvas, content: &CalendarContent, places: &CalendarLayout, painter: &mut Painter) {
    let palette = painter.palette();
    canvas.fill(places.line, palette.popover.mix(palette.text, BUTTON_SHARE));
    if !content.has_messages {
        draw_no_messages(canvas, places.list, painter);
        return;
    }
    let share = if content.hovered == Some(Target::ClearNotifications) {
        HOVERED_SHARE
    } else {
        BUTTON_SHARE
    };
    let color = palette.popover.mix(palette.text, share);
    canvas.fill_rounded(places.clear, places.clear.height / 2.0, color);
    let style = TextStyle::new(TEXT_SIZE, palette.text)
        .weight(Weight::Bold)
        .align(Align::Center);
    painter.text.draw(canvas, "Clear", places.clear, style);
}

fn draw_no_messages(canvas: &mut Canvas, place: Rect, painter: &mut Painter) {
    const SYMBOL_SIZE: f32 = 64.0;
    const SPACING: f32 = 12.0;
    const TEXT_HEIGHT: f32 = 28.0;
    const TEXT_SIZE: f32 = 17.0;
    let palette = painter.palette();
    let color = palette.popover.mix(palette.text, DIM_SHARE);
    let height = SYMBOL_SIZE + SPACING + TEXT_HEIGHT;
    let center = place.center();
    let symbol_center = Point::new(center.x, center.y - (height - SYMBOL_SIZE) / 2.0);
    let symbol = Rect::centered_at(symbol_center, Size::new(SYMBOL_SIZE, SYMBOL_SIZE));
    painter.symbol(canvas, "preferences-system-notifications-symbolic", symbol, color);
    let text = Rect::new(place.x, symbol.bottom() + SPACING, place.width, TEXT_HEIGHT);
    let style = TextStyle::new(TEXT_SIZE, color)
        .weight(Weight::Bold)
        .align(Align::Center);
    painter.text.draw(canvas, "No Notifications", text, style);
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
        let places = content.layout();
        let rect = menu_rect(button, places.size, screen_width);
        if content.has_messages {
            scene.target(places.clear.translated(rect.x, rect.y), Target::ClearNotifications);
        }
        for (place, target) in content.cards.targets(places.cards) {
            scene.target(place.translated(rect.x, rect.y), target);
        }
        for offset in 0..DAYS_SHOWN {
            let place = day_place(places.days, offset);
            scene.target(place.translated(rect.x, rect.y), Target::CalendarDay(offset));
        }
        let texture = self
            .calendar
            .get(content, |content| draw_calendar(content, &places, painter));
        scene.picture(&texture, rect, 1.0);
        scene.target(places.previous.translated(rect.x, rect.y), Target::PreviousMonth);
        scene.target(places.next.translated(rect.x, rect.y), Target::NextMonth);
        scene.target(places.today.translated(rect.x, rect.y), Target::Today);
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
            let last_shown = first_shown_day(day).saturating_add((DAYS_SHOWN - 1).days());
            assert!(last_shown >= day.last_of_month());
        }
    }
}
