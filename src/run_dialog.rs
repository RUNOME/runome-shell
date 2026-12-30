//! The question for a command to run.

use rmutter::{KeyPress, Keysym, Texture};
use rtk::{
    Align, Rect, Size, TextStyle,
    apps::{is_in_path, split_command},
};

use crate::{
    dialog_parts::{self, BUTTON_HEIGHT, Buttons, PADDING, Spoken, TITLE_HEIGHT},
    painter::{Cached, Look, Painter, SMALL_TEXT_SIZE},
    prompt::{Entered, FIELD_SIZE, draw_field},
    scene::Scene,
    targets::Target,
};

const TITLE: &str = "Run a Command";
const SIZE: Size = Size::new(420.0, 236.0);
const MESSAGE_HEIGHT: f32 = 28.0;
/// Longer lines do not come from a person.
const MAX_CHARACTERS: usize = 1000;

#[derive(Default)]
pub struct RunDialog {
    text: String,
    message: &'static str,
    picture: Cached<(Look, String, &'static str, Option<Target>)>,
}

impl RunDialog {
    pub fn key(&mut self, press: KeyPress) {
        self.message = "";
        if press.key == Keysym::BackSpace {
            self.text.pop();
        } else if let Some(character) = press.character.filter(|character| !character.is_control())
            && self.text.chars().count() < MAX_CHARACTERS
        {
            self.text.push(character);
        }
    }

    /// Returns what the question says.
    pub fn spoken(&self) -> Spoken {
        Spoken {
            field: Some(Spoken::text_field("Command", &self.text)),
            note: self.message.to_owned(),
            ..Spoken::new(TITLE, String::new(), "Run")
        }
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

    pub fn paint(
        &mut self,
        room: Size,
        hovered: Option<Target>,
        shade: &Texture,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        let key = (
            painter.look,
            self.text.clone(),
            self.message,
            dialog_parts::hovered_button(hovered),
        );
        let texture = self.picture.get(key, |(_, text, message, hovered)| {
            draw(text, message, *hovered, painter)
        });
        dialog_parts::place(&texture, SIZE, room, shade, scene);
    }
}

fn draw(text: &str, message: &str, hovered: Option<Target>, painter: &mut Painter) -> Texture {
    let buttons = Buttons {
        is_ready: !text.trim().is_empty(),
        ..Buttons::confirm("Run")
    };
    let mut canvas = dialog_parts::draw_frame(SIZE, TITLE, buttons, hovered, painter);
    let palette = painter.palette();
    let field_x = (SIZE.width - FIELD_SIZE.width) / 2.0;
    let field_y = PADDING + TITLE_HEIGHT + PADDING / 2.0;
    let field = Rect::new(field_x, field_y, FIELD_SIZE.width, FIELD_SIZE.height);
    let entered = Entered::Text(text.to_owned());
    draw_field(&mut canvas, painter, field, &entered, "Command", palette);
    let message_y = SIZE.height - PADDING - BUTTON_HEIGHT - MESSAGE_HEIGHT - PADDING / 2.0;
    let place = Rect::new(PADDING, message_y, SIZE.width - PADDING * 2.0, MESSAGE_HEIGHT);
    let style = TextStyle::new(SMALL_TEXT_SIZE, palette.dim_text).align(Align::Center);
    painter.text.draw(&mut canvas, message, place, style);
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
