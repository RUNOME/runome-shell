//! The cards below the days of the calendar with events, clocks of other places and the weather.

use rtk::{Align, Canvas, Color, Point, Rect, Size, TextStyle, Weight};

use crate::{
    painter::{Painter, SMALL_TEXT_SIZE, TEXT_SIZE},
    targets::Target,
};

const PADDING: f32 = 12.0;
const SPACING: f32 = 8.0;
const TITLE_HEIGHT: f32 = 20.0;
const ROW_HEIGHT: f32 = 26.0;
const RADIUS: f32 = 12.0;
/// Room for the time, the symbol and the degrees of an hour.
const HOURS_HEIGHT: f32 = 72.0;
const BUTTON_SIZE: f32 = 24.0;
const SYMBOL_SIZE: f32 = 16.0;
/// How much of the text color is in a card, below the pointer and otherwise.
const CARD_SHARE: f32 = 0.05;
const HOVERED_SHARE: f32 = 0.1;
const DIM_SHARE: f32 = 0.55;
/// Other cards give up their rows before the events get fewer than this.
const FEW_EVENTS: usize = 2;
/// More rows than this would push the other cards off the screen.
const MAX_ROWS: usize = 5;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct EventRow {
    pub time: String,
    pub title: String,
    /// The name of an event that can be removed here.
    pub id: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClockRow {
    pub name: String,
    pub time: String,
    /// How many hours the place is ahead.
    pub offset: String,
}

/// The weather at a place now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WeatherRow {
    pub name: String,
    pub symbol: &'static str,
    pub words: &'static str,
    pub degrees: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct HourColumn {
    pub time: String,
    pub symbol: &'static str,
    pub degrees: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WeatherCard {
    pub places: Vec<WeatherRow>,
    /// The next hours at the first place.
    pub hours: Vec<HourColumn>,
}

/// What the cards show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CardsContent {
    /// The day of the events.
    pub title: String,
    pub events: Vec<EventRow>,
    pub clocks: Vec<ClockRow>,
    pub weather: WeatherCard,
}

/// How many rows each card shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rows {
    events: usize,
    clocks: usize,
    weather: usize,
    has_hours: bool,
}

/// Returns the height of a card with a title and rows, where a card without rows is a single line.
fn card_height(rows: usize) -> f32 {
    PADDING * 2.0 + TITLE_HEIGHT + ROW_HEIGHT * rows as f32
}

impl Rows {
    fn heights(self) -> [f32; 3] {
        let hours = if self.has_hours { HOURS_HEIGHT } else { 0.0 };
        [
            card_height(self.events),
            card_height(self.clocks),
            card_height(self.weather) + hours,
        ]
    }

    fn height(self) -> f32 {
        self.heights().iter().map(|height| height + SPACING).sum()
    }

    /// Leaves out the least important rows until the cards fit.
    fn fitting(mut self, room: f32) -> Self {
        while self.height() > room {
            if self.events > FEW_EVENTS {
                self.events -= 1;
            } else if self.has_hours {
                self.has_hours = false;
            } else if self.weather > 1 {
                self.weather -= 1;
            } else if self.clocks > 1 {
                self.clocks -= 1;
            } else if self.events > 1 {
                self.events -= 1;
            } else {
                break;
            }
        }
        self
    }
}

impl CardsContent {
    fn rows(&self, room: f32) -> Rows {
        let rows = Rows {
            // A day without events says so in a row.
            events: self.events.len().clamp(1, MAX_ROWS),
            clocks: self.clocks.len().min(MAX_ROWS),
            weather: self.weather.places.len().min(MAX_ROWS),
            has_hours: !self.weather.hours.is_empty(),
        };
        rows.fitting(room)
    }

    /// Returns the height of all cards, which is not more than the room unless nothing can be left out.
    pub fn height(&self, room: f32) -> f32 {
        self.rows(room).height()
    }

    /// Returns where the parts that react to the pointer are, the front ones first.
    pub fn targets(&self, place: Rect) -> Vec<(Rect, Target)> {
        let rows = self.rows(place.height);
        let [events, clocks, weather] = card_places(place, rows);
        let mut targets = vec![(add_button(events), Target::AddEvent)];
        for (index, event) in self.events.iter().take(rows.events).enumerate() {
            if !event.id.is_empty() {
                targets.push((remove_button(row_place(events, index)), Target::RemoveEvent(index)));
            }
        }
        targets.push((clocks, Target::WorldClocks));
        targets.push((weather, Target::Weather));
        targets
    }

    pub fn draw(&self, canvas: &mut Canvas, place: Rect, hovered: Option<Target>, painter: &mut Painter) {
        let rows = self.rows(place.height);
        let [events, clocks, weather] = card_places(place, rows);
        let mut pen = Pen::new(canvas, painter, hovered);
        pen.events(self, events, rows.events);
        pen.clocks(&self.clocks, clocks, rows.clocks);
        pen.weather(&self.weather, weather, rows);
    }
}

fn card_places(place: Rect, rows: Rows) -> [Rect; 3] {
    let mut y = place.y;
    rows.heights().map(|height| {
        let card = Rect::new(place.x, y, place.width, height);
        y += height + SPACING;
        card
    })
}

fn row_place(card: Rect, index: usize) -> Rect {
    let y = card.y + PADDING + TITLE_HEIGHT + ROW_HEIGHT * index as f32;
    Rect::new(card.x + PADDING, y, card.width - PADDING * 2.0, ROW_HEIGHT)
}

fn add_button(card: Rect) -> Rect {
    let center = Point::new(
        card.right() - PADDING - BUTTON_SIZE / 2.0,
        card.y + PADDING + TITLE_HEIGHT / 2.0,
    );
    Rect::centered_at(center, Size::new(BUTTON_SIZE, BUTTON_SIZE))
}

fn remove_button(row: Rect) -> Rect {
    let center = Point::new(row.right() - BUTTON_SIZE / 2.0, row.center().y);
    Rect::centered_at(center, Size::new(BUTTON_SIZE, BUTTON_SIZE))
}

/// Draws cards with the colors of the menu.
struct Pen<'a> {
    canvas: &'a mut Canvas,
    painter: &'a mut Painter,
    hovered: Option<Target>,
    text: Color,
    dim: Color,
}

impl<'a> Pen<'a> {
    fn new(canvas: &'a mut Canvas, painter: &'a mut Painter, hovered: Option<Target>) -> Self {
        let palette = painter.palette();
        Self {
            canvas,
            painter,
            hovered,
            text: palette.text,
            dim: palette.popover.mix(palette.text, DIM_SHARE),
        }
    }

    fn write(&mut self, text: &str, place: Rect, style: TextStyle) {
        self.painter.text.draw(self.canvas, text, place, style);
    }

    /// Draws the card itself, and its title in the dim color when that is all it has.
    fn card(&mut self, card: Rect, title: &str, target: Option<Target>, is_empty: bool) {
        let share = if target.is_some() && self.hovered == target {
            HOVERED_SHARE
        } else {
            CARD_SHARE
        };
        self.canvas.fill_rounded(card, RADIUS, self.text.with_opacity(share));
        let place = Rect::new(
            card.x + PADDING,
            card.y + PADDING,
            card.width - PADDING * 2.0,
            TITLE_HEIGHT,
        );
        let color = if is_empty { self.dim } else { self.text };
        self.write(title, place, TextStyle::new(TEXT_SIZE, color).weight(Weight::Bold));
    }

    fn button(&mut self, place: Rect, symbol: &str, target: Target) {
        if self.hovered == Some(target) {
            let color = self.text.with_opacity(HOVERED_SHARE);
            self.canvas.fill_circle(place.center(), place.width / 2.0, color);
        }
        let symbol_place = Rect::centered_at(place.center(), Size::new(SYMBOL_SIZE, SYMBOL_SIZE));
        self.painter.symbol(self.canvas, symbol, symbol_place, self.text);
    }

    fn events(&mut self, content: &CardsContent, card: Rect, rows: usize) {
        const TIME_WIDTH: f32 = 68.0;
        let small = TextStyle::new(SMALL_TEXT_SIZE, self.dim);
        self.card(card, &content.title, None, false);
        self.button(add_button(card), "list-add-symbolic", Target::AddEvent);
        if content.events.is_empty() {
            self.write("No Events", row_place(card, 0), small);
            return;
        }
        let hidden = content.events.len() - rows.min(content.events.len());
        for (index, event) in content.events.iter().take(rows).enumerate() {
            let row = row_place(card, index);
            if hidden > 0 && index + 1 == rows {
                self.write(&format!("{} more", hidden + 1), row, small);
                return;
            }
            let (time, rest) = (Rect::new(row.x, row.y, TIME_WIDTH, row.height), row.width - TIME_WIDTH);
            let title = Rect::new(time.right(), row.y, rest - BUTTON_SIZE, row.height);
            self.write(&event.time, time, small);
            self.write(&event.title, title, TextStyle::new(SMALL_TEXT_SIZE, self.text));
            if !event.id.is_empty() {
                let target = Target::RemoveEvent(index);
                self.button(remove_button(row), "window-close-symbolic", target);
            }
        }
    }

    fn clocks(&mut self, clocks: &[ClockRow], card: Rect, rows: usize) {
        const TIME_WIDTH: f32 = 74.0;
        const OFFSET_WIDTH: f32 = 50.0;
        let title = if clocks.is_empty() {
            "Add World Clocks…"
        } else {
            "World Clocks"
        };
        self.card(card, title, Some(Target::WorldClocks), clocks.is_empty());
        let small = TextStyle::new(SMALL_TEXT_SIZE, self.text);
        for (index, clock) in clocks.iter().take(rows).enumerate() {
            let row = row_place(card, index);
            let offset = Rect::new(row.right() - OFFSET_WIDTH, row.y, OFFSET_WIDTH, row.height);
            let time = Rect::new(offset.x - TIME_WIDTH, row.y, TIME_WIDTH, row.height);
            let name = Rect::new(row.x, row.y, time.x - row.x, row.height);
            self.write(&clock.name, name, small);
            self.write(&clock.time, time, small.align(Align::End));
            let dim = TextStyle::new(SMALL_TEXT_SIZE, self.dim).align(Align::End);
            self.write(&clock.offset, offset, dim);
        }
    }

    fn weather(&mut self, weather: &WeatherCard, card: Rect, rows: Rows) {
        const DEGREES_WIDTH: f32 = 40.0;
        const WORDS_WIDTH: f32 = 96.0;
        let title = if weather.places.is_empty() {
            "Select Weather Location…"
        } else {
            "Weather"
        };
        self.card(card, title, Some(Target::Weather), weather.places.is_empty());
        for (index, place) in weather.places.iter().take(rows.weather).enumerate() {
            let small = TextStyle::new(SMALL_TEXT_SIZE, self.text);
            let row = row_place(card, index);
            let degrees = Rect::new(row.right() - DEGREES_WIDTH, row.y, DEGREES_WIDTH, row.height);
            let words = Rect::new(degrees.x - WORDS_WIDTH, row.y, WORDS_WIDTH, row.height);
            self.write(&place.name, Rect::new(row.x, row.y, words.x - row.x, row.height), small);
            let dim = TextStyle::new(SMALL_TEXT_SIZE, self.dim).align(Align::End);
            self.write(place.words, words, dim);
            self.write(&place.degrees, degrees, small.align(Align::End));
        }
        if rows.has_hours {
            let top = row_place(card, rows.weather).y;
            let place = Rect::new(card.x, top, card.width, HOURS_HEIGHT);
            self.hours(&weather.hours, place);
        }
    }

    /// Draws the next hours side by side.
    fn hours(&mut self, hours: &[HourColumn], place: Rect) {
        const TEXT_HEIGHT: f32 = 20.0;
        const TOP: f32 = 6.0;
        const SYMBOL_GAP: f32 = 4.0;
        const HOUR_TEXT_SIZE: f32 = 12.0;
        let width = place.width / hours.len() as f32;
        for (index, hour) in hours.iter().enumerate() {
            let x = place.x + width * index as f32;
            let time = Rect::new(x, place.y + TOP, width, TEXT_HEIGHT);
            let style = TextStyle::new(HOUR_TEXT_SIZE, self.dim).align(Align::Center);
            self.write(&hour.time, time, style);
            let symbol = Rect::new(
                (x + (width - SYMBOL_SIZE) / 2.0).round(),
                time.bottom() + SYMBOL_GAP,
                SYMBOL_SIZE,
                SYMBOL_SIZE,
            );
            self.painter.symbol(self.canvas, hour.symbol, symbol, self.text);
            let degrees = Rect::new(x, symbol.bottom() + SYMBOL_GAP, width, TEXT_HEIGHT);
            let style = TextStyle::new(SMALL_TEXT_SIZE, self.text)
                .weight(Weight::Bold)
                .align(Align::Center);
            self.write(&hour.degrees, degrees, style);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: f32 = 1000.0;

    fn content(events: usize, clocks: usize, places: usize) -> CardsContent {
        let event = |index: usize| EventRow {
            id: if index == 0 { "own".to_owned() } else { String::new() },
            ..EventRow::default()
        };
        CardsContent {
            title: "Today".to_owned(),
            events: (0..events).map(event).collect(),
            clocks: vec![ClockRow::default(); clocks],
            weather: WeatherCard {
                places: vec![WeatherRow::default(); places],
                hours: vec![HourColumn::default(); places],
            },
        }
    }

    #[test]
    fn cards_shrink_on_small_screens() {
        let full = content(9, 3, 2);
        assert_eq!(full.rows(ROOM).events, MAX_ROWS);
        let room = 300.0;
        assert!(full.height(room) <= room);
        assert!(full.height(ROOM) > room);
        // The places that the user added matter more than the next hours.
        let without_hours = content(2, 3, 2);
        let tight = without_hours.rows(without_hours.height(ROOM) - 1.0);
        assert_eq!(
            (tight.events, tight.clocks, tight.weather, tight.has_hours),
            (2, 3, 2, false)
        );
        let smallest = full.rows(0.0);
        assert_eq!((smallest.events, smallest.clocks, smallest.weather), (1, 1, 1));
        assert!(!smallest.has_hours);
    }

    #[test]
    fn an_empty_day_still_has_a_row() {
        let empty = content(0, 0, 0);
        assert_eq!(empty.rows(ROOM).events, 1);
        assert_eq!(
            empty.height(ROOM),
            card_height(1) + card_height(0) * 2.0 + SPACING * 3.0
        );
    }

    #[test]
    fn only_own_events_can_be_removed() {
        let targets = content(3, 1, 1).targets(Rect::new(0.0, 0.0, 280.0, ROOM));
        let removable = targets
            .iter()
            .filter(|(_, target)| matches!(target, Target::RemoveEvent(_)));
        assert_eq!(removable.count(), 1);
        assert_eq!(targets[0].1, Target::AddEvent);
        // A click on anything else would only close the menu.
        assert!(targets.iter().all(|(_, target)| target.is_in_menu()));
    }
}
