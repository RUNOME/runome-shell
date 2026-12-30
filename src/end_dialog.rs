//! Asks before the user leaves, because programs lose what is not saved.

use rmutter::Texture;
use rtk::{Align, Rect, Size, TextStyle};

use crate::{
    dialog_parts::{self, Buttons, PADDING, Spoken, TITLE_HEIGHT, draw_frame, hovered_button},
    painter::{Cached, Look, Painter, SMALL_TEXT_SIZE, TEXT_SIZE},
    scene::Scene,
    session::{Ending, Refusal},
    targets::Target,
};

const SIZE: Size = Size::new(440.0, 196.0);
const LINE_HEIGHT: f32 = 24.0;
const LINE_SPACING: f32 = 6.0;

#[derive(Clone, Debug, PartialEq)]
enum Stage {
    Asking,
    /// The session was asked to end and did not answer yet.
    Waiting,
    Refused(Refusal),
}

#[derive(Clone, Debug, PartialEq)]
pub struct EndDialog {
    ending: Ending,
    stage: Stage,
}

/// What a dialog looks like, to know when to draw it again.
#[derive(Clone, Debug, PartialEq)]
struct Content {
    dialog: EndDialog,
    look: Look,
    hovered: Option<Target>,
}

#[derive(Default)]
pub struct EndDialogPicture {
    dialog: Cached<Content>,
}

impl EndDialog {
    pub fn new(ending: Ending) -> Self {
        Self {
            ending,
            stage: Stage::Asking,
        }
    }

    /// Returns what to ask the session for, unless it is still busy with the last request.
    pub fn confirm(&mut self) -> Option<(Ending, bool)> {
        let is_forced = match &self.stage {
            Stage::Waiting => return None,
            Stage::Asking | Stage::Refused(Refusal::Failed(_)) => false,
            Stage::Refused(Refusal::Busy(_)) => true,
        };
        self.stage = Stage::Waiting;
        Some((self.ending, is_forced))
    }

    pub fn refused(&mut self, refusal: Refusal) {
        self.stage = Stage::Refused(refusal);
    }

    /// Returns two lines that explain what happens.
    fn message(&self) -> (String, String) {
        match &self.stage {
            Stage::Asking | Stage::Waiting => (
                "All programs will be closed.".to_owned(),
                "Save your work before you continue.".to_owned(),
            ),
            Stage::Refused(Refusal::Busy(reason)) => match reason.split_once(": ") {
                Some((program, why)) => (program.to_owned(), why.to_owned()),
                None => (reason.clone(), String::new()),
            },
            Stage::Refused(Refusal::Failed(reason)) => ("That did not work.".to_owned(), reason.clone()),
        }
    }

    /// Returns what the question says.
    pub fn spoken(&self) -> Spoken {
        let (first, second) = self.message();
        Spoken::new(self.ending.name(), format!("{first} {second}"), &self.confirm_name())
    }

    fn confirm_name(&self) -> String {
        match self.stage {
            Stage::Refused(Refusal::Busy(_)) => format!("{} Anyway", self.ending.name()),
            Stage::Refused(Refusal::Failed(_)) => "Try Again".to_owned(),
            Stage::Asking | Stage::Waiting => self.ending.name().to_owned(),
        }
    }
}

fn draw(content: &Content, painter: &mut Painter) -> Texture {
    let palette = painter.palette();
    let dialog = &content.dialog;
    let mut canvas = draw_frame(
        SIZE,
        dialog.ending.name(),
        Buttons::confirm(&dialog.confirm_name()),
        content.hovered,
        painter,
    );
    let (first, second) = dialog.message();
    let first_line = Rect::new(
        PADDING,
        PADDING + TITLE_HEIGHT + LINE_SPACING,
        SIZE.width - PADDING * 2.0,
        LINE_HEIGHT,
    );
    let normal = TextStyle::new(TEXT_SIZE, palette.text).align(Align::Center);
    painter.text.draw(&mut canvas, &first, first_line, normal);
    let small = TextStyle::new(SMALL_TEXT_SIZE, palette.dim_text).align(Align::Center);
    let second_line = first_line.translated(0.0, LINE_HEIGHT);
    painter.text.draw(&mut canvas, &second, second_line, small);
    Texture::new(&canvas)
}

impl EndDialogPicture {
    pub fn paint(
        &mut self,
        dialog: &EndDialog,
        screen: Size,
        hovered: Option<Target>,
        shade: &Texture,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        let content = Content {
            dialog: dialog.clone(),
            look: painter.look,
            hovered: hovered_button(hovered),
        };
        let texture = self.dialog.get(content, |content| draw(content, painter));
        dialog_parts::place(&texture, SIZE, screen, shade, scene);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_busy_program_makes_the_next_request_forced() {
        let mut dialog = EndDialog::new(Ending::Restart);
        assert_eq!(dialog.confirm(), Some((Ending::Restart, false)));
        assert_eq!(dialog.confirm(), None, "a second click changes nothing");
        dialog.refused(Refusal::Failed("no answer".to_owned()));
        assert_eq!(dialog.confirm(), Some((Ending::Restart, false)));
        dialog.refused(Refusal::Busy("Files is busy: copying".to_owned()));
        assert_eq!(dialog.message(), ("Files is busy".to_owned(), "copying".to_owned()));
        assert_eq!(dialog.confirm(), Some((Ending::Restart, true)));
    }
}
