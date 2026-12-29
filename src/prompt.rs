//! The question for a password, as shown on the lock screen and the login screen.

use rlibadwaita::Palette;
use rmutter::Texture;
use rtk::{Align, Canvas, Point, Rect, Size, TextStyle, Weight};

use crate::painter::{Look, Painter, SMALL_TEXT_SIZE, TEXT_SIZE};

pub const PROMPT_SIZE: Size = Size::new(420.0, 270.0);
const AVATAR_SIZE: f32 = 112.0;
const NAME_HEIGHT: f32 = 44.0;
const NAME_TEXT_SCALE: f32 = 1.3;
pub const FIELD_SIZE: Size = Size::new(300.0, 44.0);
const FIELD_MARGIN: f32 = 20.0;
const MESSAGE_HEIGHT: f32 = 32.0;
const DOT_RADIUS: f32 = 4.0;

/// What the field shows of the text in it.
#[derive(Clone, Debug, PartialEq)]
pub enum Entered {
    /// One dot for each character of a secret.
    Dots(usize),
    Text(String),
}

/// What the question looks like, without any secret.
#[derive(Clone, Debug, PartialEq)]
pub struct Prompt {
    pub look: Look,
    pub title: String,
    /// What an empty field says.
    pub hint: String,
    pub entered: Entered,
    pub message: String,
}

/// Draws a circle with a person in it.
pub fn draw_avatar(canvas: &mut Canvas, painter: &mut Painter, center: Point, size: f32) {
    const PERSON_SHARE: f32 = 0.5;
    let palette = painter.dark_palette();
    canvas.fill_circle(center, size / 2.0, palette.control_hover);
    let person_size = size * PERSON_SHARE;
    let person = Rect::centered_at(center, Size::new(person_size, person_size));
    painter.symbol(canvas, "avatar-default-symbolic", person, palette.text);
}

pub fn draw_prompt(content: &Prompt, painter: &mut Painter) -> Texture {
    let palette = painter.dark_palette();
    let mut canvas = painter.canvas(PROMPT_SIZE);
    let center_x = PROMPT_SIZE.width / 2.0;
    draw_avatar(
        &mut canvas,
        painter,
        Point::new(center_x, AVATAR_SIZE / 2.0),
        AVATAR_SIZE,
    );

    let name_rect = Rect::new(0.0, AVATAR_SIZE, PROMPT_SIZE.width, NAME_HEIGHT);
    let name_style = TextStyle::new(TEXT_SIZE * NAME_TEXT_SCALE, palette.text).weight(Weight::Bold);
    let centered = name_style.align(Align::Center);
    painter.text.draw(&mut canvas, &content.title, name_rect, centered);

    let field_center = Point::new(center_x, name_rect.bottom() + FIELD_SIZE.height / 2.0);
    let field = Rect::centered_at(field_center, FIELD_SIZE);
    draw_field(&mut canvas, painter, field, &content.entered, &content.hint, palette);

    let message_y = field.bottom() + MESSAGE_HEIGHT / 2.0;
    let message_rect = Rect::new(0.0, message_y, PROMPT_SIZE.width, MESSAGE_HEIGHT);
    let style = TextStyle::new(SMALL_TEXT_SIZE, palette.text).align(Align::Center);
    painter.text.draw(&mut canvas, &content.message, message_rect, style);
    Texture::new(&canvas)
}

/// Draws a field with what was typed, or with a hint while it is empty.
pub fn draw_field(
    canvas: &mut Canvas,
    painter: &mut Painter,
    field: Rect,
    entered: &Entered,
    hint: &str,
    palette: Palette,
) {
    canvas.fill_rounded(field, field.height / 2.0, palette.control_hover);
    let inside = Rect::new(
        field.x + FIELD_MARGIN,
        field.y,
        field.width - FIELD_MARGIN * 2.0,
        field.height,
    );
    let hint_style = TextStyle::new(TEXT_SIZE, palette.dim_text).align(Align::Center);
    match entered {
        Entered::Dots(0) => painter.text.draw(canvas, hint, inside, hint_style),
        Entered::Text(text) if text.is_empty() => painter.text.draw(canvas, hint, inside, hint_style),
        Entered::Text(text) => {
            let style = TextStyle::new(TEXT_SIZE, palette.text).align(Align::Center);
            painter.text.draw(canvas, text, inside, style);
        }
        Entered::Dots(count) => {
            for center in dot_centers(*count, field) {
                canvas.fill_circle(center, DOT_RADIUS, palette.text);
            }
        }
    }
}

/// Returns one place for each character, as many as fit.
fn dot_centers(count: usize, field: Rect) -> impl Iterator<Item = Point> {
    const DOT_DISTANCE: f32 = 14.0;
    let fitting = ((field.width - FIELD_MARGIN * 2.0) / DOT_DISTANCE) as usize;
    let shown = count.min(fitting);
    let first_x = field.center().x - shown.saturating_sub(1) as f32 * DOT_DISTANCE / 2.0;
    let y = field.center().y;
    (0..shown).map(move |index| Point::new(first_x + index as f32 * DOT_DISTANCE, y))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::typing::MAX_CHARACTERS;

    #[test]
    fn dots_stay_inside_of_the_field() {
        let field = Rect::from_size(FIELD_SIZE);
        assert_eq!(dot_centers(3, field).count(), 3);
        assert!(dot_centers(MAX_CHARACTERS, field).all(|center| field.contains(center)));
    }
}
