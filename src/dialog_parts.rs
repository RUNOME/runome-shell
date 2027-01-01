//! What every dialog in the middle of the screen has in common.

use rmutter::Texture;
use rtk::{
    Align, Canvas, Point, Rect, Size, TextStyle, Weight,
    reader::{Caret, PartKind, ReadableText},
};

use crate::{
    painter::{Painter, SMALL_TEXT_SIZE, TEXT_SIZE},
    prompt::Entered,
    scene::Scene,
    targets::Target,
};

pub const RADIUS: f32 = 28.0;
pub const PADDING: f32 = 24.0;
pub const TITLE_HEIGHT: f32 = 32.0;
pub const BUTTON_HEIGHT: f32 = 44.0;
pub const BUTTON_SPACING: f32 = 12.0;
const TITLE_TEXT_SCALE: f32 = 1.3;
pub const SHADE_OPACITY: f32 = 0.5;

/// Returns the button under the pointer when it belongs to a dialog.
pub fn hovered_button(hovered: Option<Target>) -> Option<Target> {
    hovered.filter(|target| matches!(target, Target::DialogCancel | Target::DialogConfirm))
}

/// Returns the places of the cancel and confirm buttons on a dialog.
fn buttons(size: Size) -> [(Rect, Target); 2] {
    let width = (size.width - PADDING * 2.0 - BUTTON_SPACING) / 2.0;
    let y = size.height - PADDING - BUTTON_HEIGHT;
    let button = |x: f32| Rect::new(x, y, width, BUTTON_HEIGHT);
    [
        (button(PADDING), Target::DialogCancel),
        (button(PADDING + width + BUTTON_SPACING), Target::DialogConfirm),
    ]
}

/// The names of the two buttons.
#[derive(Clone, Copy, Debug)]
pub struct Buttons<'a> {
    pub cancel: &'a str,
    pub confirm: &'a str,
    /// Whether the confirm button does something yet.
    pub is_ready: bool,
}

impl<'a> Buttons<'a> {
    pub fn confirm(confirm: &'a str) -> Self {
        Self {
            cancel: "Cancel",
            confirm,
            is_ready: true,
        }
    }
}

/// What a question says to people who cannot see it.
#[derive(Clone, Debug, PartialEq)]
pub struct Spoken {
    pub title: String,
    pub body: String,
    pub field: Option<SpokenField>,
    /// What went wrong or is worth knowing.
    pub note: String,
    pub cancel: String,
    pub confirm: String,
}

/// A field for the answer to a question.
#[derive(Clone, Debug, PartialEq)]
pub struct SpokenField {
    pub name: String,
    pub entered: Entered,
}

impl SpokenField {
    /// Returns the field with its text, which is only dots for a secret.
    pub fn kind(&self) -> PartKind {
        let (line, is_secret) = match &self.entered {
            Entered::Dots(count) => ("•".repeat(*count), true),
            Entered::Text(text) => (text.clone(), false),
        };
        let caret = Caret {
            line: 0,
            letter: line.chars().count(),
        };
        let text = ReadableText {
            lines: vec![line],
            caret,
            anchor: caret,
        };
        if is_secret {
            PartKind::SecretField(text)
        } else {
            PartKind::Field(text)
        }
    }
}

impl Spoken {
    /// Describes a question with the usual buttons.
    pub fn new(title: &str, body: String, confirm: &str) -> Self {
        Self {
            title: title.to_owned(),
            body,
            field: None,
            note: String::new(),
            cancel: "Cancel".to_owned(),
            confirm: confirm.to_owned(),
        }
    }

    pub fn text_field(name: &str, text: &str) -> SpokenField {
        SpokenField {
            name: name.to_owned(),
            entered: Entered::Text(text.to_owned()),
        }
    }
}

/// Starts a dialog with its title and both buttons.
pub fn draw_frame(
    size: Size,
    title: &str,
    names: Buttons<'_>,
    hovered: Option<Target>,
    painter: &mut Painter,
) -> Canvas {
    let palette = painter.palette();
    let mut canvas = painter.popover(size, RADIUS);
    let title_style = TextStyle::new(TEXT_SIZE * TITLE_TEXT_SCALE, palette.text)
        .weight(Weight::Heavy)
        .align(Align::Center);
    let title_rect = Rect::new(PADDING, PADDING, size.width - PADDING * 2.0, TITLE_HEIGHT);
    painter.text.draw(&mut canvas, title, title_rect, title_style);
    for (rect, target) in buttons(size) {
        let is_confirm = target == Target::DialogConfirm;
        let label = if is_confirm { names.confirm } else { names.cancel };
        let is_main = is_confirm && names.is_ready;
        let is_hovered = hovered == Some(target) && (is_main || !is_confirm);
        draw_button(&mut canvas, painter, rect, label, is_main, is_hovered);
    }
    canvas
}

fn draw_button(canvas: &mut Canvas, painter: &mut Painter, rect: Rect, label: &str, is_main: bool, is_hovered: bool) {
    let palette = painter.palette();
    let (background, ink) = match (is_main, is_hovered) {
        (true, false) => (palette.accent, palette.accent_text),
        (true, true) => (palette.accent_hover, palette.accent_text),
        (false, false) => (palette.control, palette.text),
        (false, true) => (palette.control_hover, palette.text),
    };
    canvas.fill_rounded(rect, rect.height / 2.0, background);
    let style = TextStyle::new(TEXT_SIZE, ink).weight(Weight::Bold).align(Align::Center);
    painter.text.draw(canvas, label, rect, style);
}

/// Returns where a dialog goes on the screen.
pub fn place_on(screen: Size, size: Size) -> Rect {
    let center = Point::new((screen.width / 2.0).round(), (screen.height / 2.0).round());
    Rect::centered_at(center, size)
}

/// Puts a dialog in the middle of the darkened screen.
pub fn place(dialog: &Texture, size: Size, screen: Size, shade: &Texture, scene: &mut Scene) {
    let rect = place_on(screen, size);
    scene.picture(dialog, rect, 1.0);
    for (button, target) in buttons(size) {
        scene.target(button.translated(rect.x, rect.y), target);
    }
    shade_screen(screen, shade, scene);
}

/// Darkens everything behind a dialog, where nothing can be clicked.
pub fn shade_screen(screen: Size, shade: &Texture, scene: &mut Scene) {
    scene.picture(shade, Rect::from_size(screen), SHADE_OPACITY);
    scene.target(Rect::from_size(screen), Target::Surface);
}
/// Draws a question with a title and two lines that explain it.
pub fn draw_message(
    size: Size,
    title: &str,
    (first, second): (&str, &str),
    buttons: Buttons,
    hovered: Option<Target>,
    painter: &mut Painter,
) -> Texture {
    const LINE_HEIGHT: f32 = 24.0;
    const LINE_SPACING: f32 = 6.0;
    let palette = painter.palette();
    let mut canvas = draw_frame(size, title, buttons, hovered, painter);
    let top = PADDING + TITLE_HEIGHT + LINE_SPACING;
    let first_line = Rect::new(PADDING, top, size.width - PADDING * 2.0, LINE_HEIGHT);
    let normal = TextStyle::new(TEXT_SIZE, palette.text).align(Align::Center);
    painter.text.draw(&mut canvas, first, first_line, normal);
    let small = TextStyle::new(SMALL_TEXT_SIZE, palette.dim_text).align(Align::Center);
    let second_line = first_line.translated(0.0, LINE_HEIGHT);
    painter.text.draw(&mut canvas, second, second_line, small);
    Texture::new(&canvas)
}
