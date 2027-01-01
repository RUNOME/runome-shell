//! A question that is answered with a line of text.

use jiff::{civil::Date, tz::TimeZone};
use rmutter::{KeyPress, Keysym, Texture};
use rtk::{Align, Rect, Size, TextStyle, Weight};
use runome_settings_daemon::events::CalendarEvent;

use crate::{
    dialog_parts::{self, PADDING, RADIUS, Spoken, TITLE_HEIGHT},
    new_event::read_event,
    painter::{Cached, Look, Painter, SMALL_TEXT_SIZE, TEXT_SIZE},
    run_dialog::RunDialog,
    scene::Scene,
};

const SIZE: Size = Size::new(400.0, 184.0);
const TITLE_TEXT_SIZE: f32 = 19.0;
const FIELD_HEIGHT: f32 = 42.0;
const FIELD_RADIUS: f32 = 9.0;
const FIELD_LINE_WIDTH: f32 = 2.0;
const FIELD_MARGIN: f32 = 12.0;
const MESSAGE_HEIGHT: f32 = 28.0;
const SPACING: f32 = 14.0;
/// Longer lines do not come from a person.
const MAX_CHARACTERS: usize = 1000;

/// The title, the text that the user types and a note below it.
#[derive(Default)]
pub struct Entry {
    pub title: String,
    pub hint: &'static str,
    pub text: String,
    /// What is wrong with the text, until the next key.
    pub message: &'static str,
    picture: Cached<(Look, String, &'static str)>,
}

impl Entry {
    pub fn new(title: String, hint: &'static str) -> Self {
        Self {
            title,
            hint,
            ..Self::default()
        }
    }

    pub fn key(&mut self, press: KeyPress) {
        if press.key == Keysym::BackSpace {
            self.text.pop();
            return;
        }
        let letter = press.character.filter(|character| !character.is_control());
        if let Some(letter) = letter.filter(|_| self.text.chars().count() < MAX_CHARACTERS) {
            self.text.push(letter);
        }
    }

    /// Returns what the question says, with the name of its field and its button.
    pub fn spoken(&self, field: &str, button: &str) -> Spoken {
        let note = if self.message.is_empty() {
            self.hint
        } else {
            self.message
        };
        Spoken {
            field: Some(Spoken::text_field(field, &self.text)),
            note: note.to_owned(),
            ..Spoken::new(&self.title, String::new(), button)
        }
    }

    pub fn paint(&mut self, room: Size, shade: &Texture, painter: &mut Painter, scene: &mut Scene) {
        let key = (painter.look, self.text.clone(), self.message);
        let (title, hint) = (&self.title, self.hint);
        let texture = self
            .picture
            .get(key, |(_, text, message)| draw((title, hint), text, message, painter));
        scene.picture(&texture, dialog_parts::place_on(room, SIZE), 1.0);
        dialog_parts::shade_screen(room, shade, scene);
    }
}

/// Returns as much of the end of a text as fits, because that is where the user types.
fn shown_end(text: &str, mut fits: impl FnMut(&str) -> bool) -> &str {
    let mut starts = text.char_indices().map(|(start, _)| start);
    let start = starts.find(|start| fits(&text[*start..]));
    start.map_or("", |start| &text[start..])
}

fn draw((title, hint): (&str, &str), text: &str, message: &str, painter: &mut Painter) -> Texture {
    let palette = painter.palette();
    let mut canvas = painter.popover(SIZE, RADIUS);
    let inside = Rect::from_size(SIZE).inset(PADDING);
    let (title_place, below) = inside.split_top(TITLE_HEIGHT);
    let title_style = TextStyle::new(TITLE_TEXT_SIZE, palette.text)
        .weight(Weight::Heavy)
        .align(Align::Center);
    painter.text.draw(&mut canvas, title, title_place, title_style);

    let field = Rect::new(below.x, below.y + SPACING, below.width, FIELD_HEIGHT);
    canvas.fill_rounded(field, FIELD_RADIUS, palette.control);
    canvas.stroke_rounded(field, FIELD_RADIUS, FIELD_LINE_WIDTH, palette.accent);
    let entry = field.inset(FIELD_MARGIN);
    let style = TextStyle::new(TEXT_SIZE, palette.text);
    let shown = shown_end(text, |text| painter.text.measure(text, style).width <= entry.width);
    painter.text.draw(&mut canvas, shown, entry, style);
    let caret_x = (entry.x + painter.text.measure(shown, style).width).round();
    canvas.fill(Rect::new(caret_x, entry.y, 1.0, entry.height), palette.text);

    let (note, color) = if message.is_empty() {
        (hint, palette.dim_text)
    } else {
        (message, palette.error_text)
    };
    let place = Rect::new(field.x, field.bottom() + PADDING / 4.0, field.width, MESSAGE_HEIGHT);
    let note_style = TextStyle::new(SMALL_TEXT_SIZE, color);
    painter.text.draw(&mut canvas, note, place, note_style);
    Texture::new(&canvas)
}

/// Asks for something to put in the calendar.
pub struct EventDialog {
    day: Date,
    entry: Entry,
}

impl EventDialog {
    pub fn new(day: Date) -> Self {
        const HINT: &str = "Start with a time, such as 2:30pm Dentist, or leave it out";
        Self {
            day,
            entry: Entry::new(day.strftime("New Event on %A, %B %-d").to_string(), HINT),
        }
    }

    /// Returns the event, or says what is missing.
    fn event(&mut self) -> Option<CalendarEvent> {
        let event = read_event(&self.entry.text, self.day, &TimeZone::system());
        if event.is_none() {
            self.entry.message = "The event needs a title";
        }
        event
    }
}

/// What the user gave as an answer.
#[derive(Debug, PartialEq)]
pub enum Answer {
    Command(Vec<String>),
    Event(CalendarEvent),
}

/// The questions of the desktop that take a line of text.
pub enum EntryDialog {
    Run(RunDialog),
    Event(EventDialog),
}

impl EntryDialog {
    pub fn key(&mut self, press: KeyPress) {
        match self {
            Self::Run(dialog) => dialog.key(press),
            Self::Event(dialog) => {
                dialog.entry.message = "";
                dialog.entry.key(press);
            }
        }
    }

    pub fn spoken(&self) -> Spoken {
        match self {
            Self::Run(dialog) => dialog.entry.spoken("Command", "Run"),
            Self::Event(dialog) => dialog.entry.spoken("Event", "Add"),
        }
    }

    /// Returns the answer if it is complete, and says what is wrong otherwise.
    pub fn answer(&mut self) -> Option<Answer> {
        match self {
            Self::Run(dialog) => dialog.command().map(Answer::Command),
            Self::Event(dialog) => dialog.event().map(Answer::Event),
        }
    }

    pub fn text(&self) -> &str {
        match self {
            Self::Run(dialog) => &dialog.entry.text,
            Self::Event(dialog) => &dialog.entry.text,
        }
    }

    pub fn paint(&mut self, room: Size, shade: &Texture, painter: &mut Painter, scene: &mut Scene) {
        let entry = match self {
            Self::Run(dialog) => &mut dialog.entry,
            Self::Event(dialog) => &mut dialog.entry,
        };
        entry.paint(room, shade, painter, scene);
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    #[test]
    fn a_long_text_shows_its_end() {
        assert_eq!(shown_end("ab", |text| text.len() <= 3), "ab");
        assert_eq!(shown_end("abcdé", |text| text.len() <= 3), "dé");
        assert_eq!(shown_end("", |_| true), "");
    }

    #[test]
    fn an_event_without_a_title_is_explained_until_the_next_key() {
        let mut dialog = EntryDialog::Event(EventDialog::new(date(2027, 1, 5)));
        assert_eq!(dialog.spoken().title, "New Event on Tuesday, January 5");
        assert_eq!(dialog.answer(), None);
        assert_eq!(dialog.spoken().note, "The event needs a title");
        for character in "Trip".chars() {
            dialog.key(KeyPress {
                key: Keysym::from_char(character),
                character: Some(character),
            });
        }
        assert!(dialog.spoken().note.starts_with("Start with a time"));
        assert!(matches!(dialog.answer(), Some(Answer::Event(event)) if event.title == "Trip"));
    }
}
