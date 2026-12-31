//! The question for a command to run.

use rmutter::{KeyPress, Keysym, Texture};
use rtk::{
    Align, Rect, Size, TextStyle, Weight,
    apps::{complete_program, is_in_path, split_command},
};

use crate::{
    dialog_parts::{self, PADDING, RADIUS, Spoken, TITLE_HEIGHT},
    painter::{Cached, Look, Painter, SMALL_TEXT_SIZE, TEXT_SIZE},
    scene::Scene,
};

const TITLE: &str = "Run a Command";
const HINT: &str = "Press ESC to close";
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
/// Older commands are forgotten.
const MAX_COMMANDS: usize = 100;

/// The commands that ran before, the last one at the end.
#[derive(Clone, Debug, Default)]
pub struct EarlierCommands(Vec<String>);

impl EarlierCommands {
    /// Adds a command, or moves it to the end if it ran before.
    pub fn add(&mut self, command: &str) {
        self.0.retain(|earlier| earlier != command);
        self.0.push(command.to_owned());
        if self.0.len() > MAX_COMMANDS {
            self.0.remove(0);
        }
    }
}

#[derive(Default)]
pub struct RunDialog {
    text: String,
    message: &'static str,
    earlier: EarlierCommands,
    /// How many commands the user went back.
    steps_back: usize,
    picture: Cached<(Look, String, &'static str)>,
}

impl RunDialog {
    pub fn new(earlier: EarlierCommands) -> Self {
        Self {
            earlier,
            ..Self::default()
        }
    }

    pub fn key(&mut self, press: KeyPress) {
        self.message = "";
        match press.key {
            Keysym::BackSpace => {
                self.text.pop();
            }
            Keysym::Up => self.go_back_to(self.steps_back + 1),
            Keysym::Down => self.go_back_to(self.steps_back.saturating_sub(1)),
            Keysym::Tab => self.complete(),
            _ => {
                let letter = press.character.filter(|character| !character.is_control());
                if let Some(letter) = letter.filter(|_| self.text.chars().count() < MAX_CHARACTERS) {
                    self.text.push(letter);
                }
            }
        }
    }

    /// Shows the command that ran so many commands ago, where zero is a new one.
    fn go_back_to(&mut self, steps: usize) {
        let commands = &self.earlier.0;
        self.steps_back = steps.min(commands.len());
        let shown = commands.len() - self.steps_back;
        self.text = commands.get(shown).cloned().unwrap_or_default();
    }

    /// Finishes the name of the program as far as it is clear.
    fn complete(&mut self) {
        let is_program = !self.text.is_empty() && !self.text.contains([' ', '/']);
        if let Some(name) = is_program.then(|| complete_program(&self.text)).flatten() {
            self.text = name;
        }
    }

    /// Returns what the question says.
    pub fn spoken(&self) -> Spoken {
        let note = if self.message.is_empty() { HINT } else { self.message };
        Spoken {
            field: Some(Spoken::text_field("Command", &self.text)),
            note: note.to_owned(),
            ..Spoken::new(TITLE, String::new(), "Run")
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Returns the words of the command, or says why it cannot run.
    pub fn command(&mut self) -> Option<Vec<String>> {
        let words = split_command(self.text.trim());
        let program = words.first()?;
        if is_in_path(program) {
            return Some(words);
        }
        self.message = "Command not found";
        None
    }

    pub fn paint(&mut self, room: Size, shade: &Texture, painter: &mut Painter, scene: &mut Scene) {
        let key = (painter.look, self.text.clone(), self.message);
        let texture = self.picture.get(key, |(_, text, message)| draw(text, message, painter));
        scene.picture(&texture, dialog_parts::place_on(room, SIZE), 1.0);
        dialog_parts::shade_screen(room, shade, scene);
    }
}

/// Returns as much of the end of a command as fits, because that is where the user types.
fn shown_end(text: &str, mut fits: impl FnMut(&str) -> bool) -> &str {
    let mut starts = text.char_indices().map(|(start, _)| start);
    let start = starts.find(|start| fits(&text[*start..]));
    start.map_or("", |start| &text[start..])
}

fn draw(text: &str, message: &str, painter: &mut Painter) -> Texture {
    let palette = painter.palette();
    let mut canvas = painter.popover(SIZE, RADIUS);
    let inside = Rect::from_size(SIZE).inset(PADDING);
    let (title, below) = inside.split_top(TITLE_HEIGHT);
    let title_style = TextStyle::new(TITLE_TEXT_SIZE, palette.text)
        .weight(Weight::Heavy)
        .align(Align::Center);
    painter.text.draw(&mut canvas, TITLE, title, title_style);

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
        (HINT, palette.dim_text)
    } else {
        (message, palette.error_text)
    };
    let place = Rect::new(field.x, field.bottom() + PADDING / 4.0, field.width, MESSAGE_HEIGHT);
    let note_style = TextStyle::new(SMALL_TEXT_SIZE, color);
    painter.text.draw(&mut canvas, note, place, note_style);
    Texture::new(&canvas)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(text: &str) -> RunDialog {
        let mut dialog = RunDialog::default();
        for character in text.chars() {
            dialog.key(KeyPress {
                key: Keysym::from_char(character),
                character: Some(character),
            });
        }
        dialog
    }

    #[test]
    fn a_command_is_split_into_words() {
        assert_eq!(
            typed("sh -c \"a b\"").command(),
            Some(vec!["sh".into(), "-c".into(), "a b".into()])
        );
    }

    fn press(dialog: &mut RunDialog, key: Keysym) {
        dialog.key(KeyPress { key, character: None });
    }

    #[test]
    fn earlier_commands_come_back_from_the_last_to_the_first() {
        let mut earlier = EarlierCommands::default();
        for command in ["one", "two", "one"] {
            earlier.add(command);
        }
        let mut dialog = RunDialog::new(earlier);
        let mut shown = Vec::new();
        for key in [Keysym::Up, Keysym::Up, Keysym::Up, Keysym::Down, Keysym::Down] {
            press(&mut dialog, key);
            shown.push(dialog.text().to_owned());
        }
        assert_eq!(shown, ["one", "two", "two", "one", ""]);
    }

    #[test]
    fn a_long_command_shows_its_end() {
        assert_eq!(shown_end("ab", |text| text.len() <= 3), "ab");
        assert_eq!(shown_end("abcdé", |text| text.len() <= 3), "dé");
        assert_eq!(shown_end("", |_| true), "");
    }

    #[test]
    fn an_unknown_command_is_explained_until_the_next_key() {
        let mut dialog = typed("surely-not-installed");
        assert_eq!(dialog.command(), None);
        assert_eq!(dialog.message, "Command not found");
        dialog.key(KeyPress {
            key: Keysym::BackSpace,
            character: None,
        });
        assert!(dialog.message.is_empty());
        assert_eq!(typed("  ").command(), None);
    }
}
