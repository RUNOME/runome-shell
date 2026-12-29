//! Asks before the user leaves, because programs lose what is not saved.

use rmutter::Texture;
use rtk::{Align, Canvas, Color, Point, Rect, Size, TextStyle, Weight};

use crate::{
    painter::{Cached, Look, Painter, SMALL_TEXT_SIZE, TEXT_SIZE},
    scene::Scene,
    session::{Ending, Refusal},
    targets::Target,
};

const SIZE: Size = Size::new(440.0, 196.0);
const RADIUS: f32 = 28.0;
const PADDING: f32 = 24.0;
const TITLE_HEIGHT: f32 = 32.0;
const LINE_HEIGHT: f32 = 24.0;
const BUTTON_HEIGHT: f32 = 44.0;
const BUTTON_SPACING: f32 = 12.0;
const TITLE_TEXT_SCALE: f32 = 1.3;
const SHADE_OPACITY: f32 = 0.5;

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
    shade: Cached<()>,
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

    fn confirm_name(&self) -> String {
        match self.stage {
            Stage::Refused(Refusal::Busy(_)) => format!("{} Anyway", self.ending.name()),
            Stage::Refused(Refusal::Failed(_)) => "Try Again".to_owned(),
            Stage::Asking | Stage::Waiting => self.ending.name().to_owned(),
        }
    }
}

/// Returns the places of the cancel and confirm buttons on the dialog.
fn buttons() -> [(Rect, Target); 2] {
    let width = (SIZE.width - PADDING * 2.0 - BUTTON_SPACING) / 2.0;
    let y = SIZE.height - PADDING - BUTTON_HEIGHT;
    let button = |x: f32| Rect::new(x, y, width, BUTTON_HEIGHT);
    [
        (button(PADDING), Target::DialogCancel),
        (button(PADDING + width + BUTTON_SPACING), Target::DialogConfirm),
    ]
}

fn draw(content: &Content, painter: &mut Painter) -> Texture {
    let palette = painter.palette();
    let mut canvas = painter.popover(SIZE, RADIUS);
    let normal = TextStyle::new(TEXT_SIZE, palette.text).align(Align::Center);
    let title = TextStyle {
        size: TEXT_SIZE * TITLE_TEXT_SCALE,
        ..normal.weight(Weight::Heavy)
    };
    let width = SIZE.width - PADDING * 2.0;
    let line = |y: f32, height: f32| Rect::new(PADDING, y, width, height);
    let name = content.dialog.ending.name();
    painter.text.draw(&mut canvas, name, line(PADDING, TITLE_HEIGHT), title);
    let (first, second) = content.dialog.message();
    let first_line = line(PADDING + TITLE_HEIGHT + BUTTON_SPACING / 2.0, LINE_HEIGHT);
    painter.text.draw(&mut canvas, &first, first_line, normal);
    let small = TextStyle::new(SMALL_TEXT_SIZE, palette.dim_text).align(Align::Center);
    let second_line = first_line.translated(0.0, LINE_HEIGHT);
    painter.text.draw(&mut canvas, &second, second_line, small);
    for (rect, target) in buttons() {
        let is_confirm = target == Target::DialogConfirm;
        let label = if is_confirm {
            content.dialog.confirm_name()
        } else {
            "Cancel".to_owned()
        };
        let is_hovered = content.hovered == Some(target);
        draw_button(&mut canvas, painter, rect, &label, is_confirm, is_hovered);
    }
    Texture::new(&canvas)
}

fn draw_button(canvas: &mut Canvas, painter: &mut Painter, rect: Rect, label: &str, is_main: bool, is_hovered: bool) {
    const HOVERED_OPACITY: f32 = 0.85;
    let palette = painter.palette();
    let (background, ink) = match (is_main, is_hovered) {
        (true, false) => (palette.text, palette.popover),
        (true, true) => (palette.text.with_opacity(HOVERED_OPACITY), palette.popover),
        (false, false) => (palette.control, palette.text),
        (false, true) => (palette.control_hover, palette.text),
    };
    canvas.fill_rounded(rect, rect.height / 2.0, background);
    let style = TextStyle::new(TEXT_SIZE, ink).weight(Weight::Bold).align(Align::Center);
    painter.text.draw(canvas, label, rect, style);
}

impl EndDialogPicture {
    pub fn paint(
        &mut self,
        dialog: &EndDialog,
        screen: Size,
        hovered: Option<Target>,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        let content = Content {
            dialog: dialog.clone(),
            look: painter.look,
            hovered: hovered.filter(|target| matches!(target, Target::DialogCancel | Target::DialogConfirm)),
        };
        let center = Point::new((screen.width / 2.0).round(), (screen.height / 2.0).round());
        let rect = Rect::centered_at(center, SIZE);
        let texture = self.dialog.get(content, |content| draw(content, painter));
        scene.picture(&texture, rect, 1.0);
        for (button, target) in buttons() {
            scene.target(button.translated(rect.x, rect.y), target);
        }
        let shade = self.shade.get((), |()| {
            let one_point = Size::new(1.0, 1.0);
            let mut canvas = painter.canvas(one_point);
            canvas.fill(Rect::from_size(one_point), Color::from_rgb(0));
            Texture::new(&canvas)
        });
        // The shade covers everything, so nothing behind the dialog can be clicked.
        scene.picture(&shade, Rect::from_size(screen), SHADE_OPACITY);
        scene.target(Rect::from_size(screen), Target::Surface);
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
