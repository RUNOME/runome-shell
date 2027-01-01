//! The question for a password, as shown on the lock screen and the login screen.

use rlibadwaita::Palette;
use rmutter::Texture;
use rtk::{Align, Canvas, Color, Point, Rect, Size, TextStyle};

use crate::{
    painter::{Cached, Look, Painter, TEXT_SIZE},
    portraits::Portrait,
    scene::Scene,
    targets::Target,
};

/// The avatar stands above the middle of the screen, which is the middle of this area.
pub const PROMPT_SIZE: Size = Size::new(560.0, 476.0);
const AVATAR_SIZE: f32 = 160.0;
const NAME_TEXT_SIZE: f32 = 27.0;
const NAME_CENTER_Y: f32 = 200.0;
const NAME_HEIGHT: f32 = 44.0;
const ENTRY_SIZE: Size = Size::new(320.0, 45.0);
const ENTRY_CENTER_Y: f32 = 275.0;
const ENTRY_RADIUS: f32 = 12.0;
/// Free space between the edge of the entry and the text.
const ENTRY_MARGIN: f32 = 11.0;
/// From the middle of the entry to its buttons.
const REVEAL_X: f32 = 106.0;
const SUBMIT_X: f32 = 138.0;
const ENTRY_BUTTON_SIZE: f32 = 32.0;
const SYMBOL_SIZE: f32 = 16.0;
/// From the middle of the entry to the button that goes back.
const BACK_X: f32 = -200.0;
const BACK_SIZE: f32 = 40.0;
const MESSAGE_CENTER_Y: f32 = 343.0;
const MESSAGE_HEIGHT: f32 = 32.0;
/// How much of the text color is in the color of an entry and of a round button.
const ENTRY_SHARE: f32 = 0.15;
const HOVERED_SHARE: f32 = 0.22;
const AVATAR_SHARE: f32 = 0.13;
const FOCUS_WIDTH: f32 = 2.0;
pub const FIELD_SIZE: Size = Size::new(300.0, 44.0);
const FIELD_MARGIN: f32 = 20.0;
const DOT_RADIUS: f32 = 4.0;
const DOT_DISTANCE: f32 = 14.0;

/// What the field shows of the text in it.
#[derive(Clone, Debug, PartialEq)]
pub enum Entered {
    /// One dot for each character of a secret.
    Dots(usize),
    Text(String),
}

/// What the question looks like.
#[derive(Clone, Debug, PartialEq)]
pub struct Prompt {
    pub look: Look,
    pub portrait: Option<Portrait>,
    pub title: String,
    /// What an empty field says.
    pub hint: String,
    pub entered: Entered,
    pub message: String,
    /// Whether something can be typed now.
    pub is_asking: bool,
    /// Whether the answer is a secret that can be shown.
    pub is_secret: bool,
    pub can_go_back: bool,
    pub hovered: Option<Target>,
}

#[derive(Default)]
pub struct PromptPicture {
    picture: Cached<Prompt>,
}

/// Returns the color of a button that lies on the background.
pub fn raised_color(palette: &Palette, is_hovered: bool) -> Color {
    palette
        .window
        .mix(palette.text, if is_hovered { HOVERED_SHARE } else { ENTRY_SHARE })
}

/// Returns the color around the part that the keyboard uses.
pub fn focus_color(palette: &Palette) -> Color {
    const TEXT_SHARE: f32 = 0.3;
    palette.accent.mix(palette.text, TEXT_SHARE)
}

/// Draws a round button with a symbol in the middle.
pub fn draw_round_button(canvas: &mut Canvas, painter: &mut Painter, place: Rect, symbol: &str, is_hovered: bool) {
    let palette = painter.dark_palette();
    canvas.fill_circle(place.center(), place.width / 2.0, raised_color(&palette, is_hovered));
    let symbol_place = Rect::centered_at(place.center(), Size::new(SYMBOL_SIZE, SYMBOL_SIZE));
    painter.symbol(canvas, symbol, symbol_place, palette.text);
}

/// Draws the picture of somebody in a circle, or a person without a picture.
pub fn draw_avatar(canvas: &mut Canvas, painter: &mut Painter, center: Point, size: f32, portrait: Option<&Portrait>) {
    /// How much of the circle the person fills, which is more in a large one.
    const PERSON_SHARE: f32 = 0.55;
    const LARGE_PERSON_SHARE: f32 = 0.62;
    let place = Rect::centered_at(center, Size::new(size, size));
    if let Some(portrait) = portrait {
        portrait.draw(canvas, place);
        return;
    }
    let palette = painter.dark_palette();
    canvas.fill_circle(center, size / 2.0, palette.text.with_opacity(AVATAR_SHARE));
    let share = if size < AVATAR_SIZE {
        PERSON_SHARE
    } else {
        LARGE_PERSON_SHARE
    };
    let person_size = size * share;
    let person = Rect::centered_at(center, Size::new(person_size, person_size));
    painter.symbol(canvas, "avatar-default-symbolic", person, palette.text);
}

/// Returns where the parts that react to the pointer are.
fn buttons(content: &Prompt) -> Vec<(Rect, Target)> {
    let button = |x: f32, size: f32| {
        let center = Point::new(PROMPT_SIZE.width / 2.0 + x, ENTRY_CENTER_Y);
        Rect::centered_at(center, Size::new(size, size))
    };
    let mut buttons = Vec::new();
    if content.can_go_back {
        buttons.push((button(BACK_X, BACK_SIZE), Target::GreeterBack));
    }
    if content.is_asking {
        buttons.push((button(SUBMIT_X, ENTRY_BUTTON_SIZE), Target::SubmitAnswer));
    }
    if content.is_asking && content.is_secret {
        buttons.push((button(REVEAL_X, ENTRY_BUTTON_SIZE), Target::RevealAnswer));
    }
    buttons
}

fn draw_entry(canvas: &mut Canvas, painter: &mut Painter, content: &Prompt) {
    const CARET_SIZE: Size = Size::new(1.5, 20.0);
    let palette = painter.dark_palette();
    let center = Point::new(PROMPT_SIZE.width / 2.0, ENTRY_CENTER_Y);
    let entry = Rect::centered_at(center, ENTRY_SIZE);
    canvas.fill_rounded(entry, ENTRY_RADIUS, raised_color(&palette, false));
    if content.is_asking {
        canvas.stroke_rounded(entry, ENTRY_RADIUS, FOCUS_WIDTH, focus_color(&palette));
    }
    let text_end = center.x + if content.is_secret { REVEAL_X } else { SUBMIT_X } - ENTRY_BUTTON_SIZE / 2.0;
    let start = entry.x + ENTRY_MARGIN;
    let inside = Rect::new(start, entry.y, text_end - start, entry.height);
    let style = TextStyle::new(TEXT_SIZE, palette.text);
    let typed_width = match &content.entered {
        Entered::Dots(count) => {
            // The last dots matter most, because they show that typing works.
            let shown = (*count).min((inside.width / DOT_DISTANCE) as usize);
            for index in 0..shown {
                let x = inside.x + (index as f32 + 0.5) * DOT_DISTANCE;
                canvas.fill_circle(Point::new(x, center.y), DOT_RADIUS, palette.text);
            }
            shown as f32 * DOT_DISTANCE
        }
        Entered::Text(text) => {
            painter.text.draw(canvas, text, inside, style);
            painter.text.measure(text, style).width.min(inside.width)
        }
    };
    if typed_width == 0.0 {
        let hint_style = TextStyle::new(TEXT_SIZE, palette.dim_text);
        painter.text.draw(canvas, &content.hint, inside, hint_style);
    }
    if content.is_asking {
        let caret = Rect::new(
            inside.x + typed_width,
            center.y - CARET_SIZE.height / 2.0,
            CARET_SIZE.width,
            CARET_SIZE.height,
        );
        canvas.fill(caret, palette.text);
    }
}

fn draw(content: &Prompt, painter: &mut Painter) -> Texture {
    let palette = painter.dark_palette();
    let mut canvas = painter.canvas(PROMPT_SIZE);
    let avatar = Point::new(PROMPT_SIZE.width / 2.0, AVATAR_SIZE / 2.0);
    draw_avatar(&mut canvas, painter, avatar, AVATAR_SIZE, content.portrait.as_ref());
    let line = |center_y: f32, height: f32| Rect::new(0.0, center_y - height / 2.0, PROMPT_SIZE.width, height);
    let name_style = TextStyle::new(NAME_TEXT_SIZE, palette.text).align(Align::Center);
    let name_place = line(NAME_CENTER_Y, NAME_HEIGHT);
    painter.text.draw(&mut canvas, &content.title, name_place, name_style);
    draw_entry(&mut canvas, painter, content);
    for (place, target) in buttons(content) {
        let is_hovered = content.hovered == Some(target);
        let is_revealed = matches!(content.entered, Entered::Text(_));
        let symbol = match target {
            Target::GreeterBack => {
                draw_round_button(&mut canvas, painter, place, "go-previous-symbolic", is_hovered);
                continue;
            }
            Target::RevealAnswer if is_revealed => "view-conceal-symbolic",
            Target::RevealAnswer => "view-reveal-symbolic",
            _ => "go-next-symbolic",
        };
        if is_hovered {
            canvas.fill_circle(place.center(), place.width / 2.0, palette.control);
        }
        let symbol_place = Rect::centered_at(place.center(), Size::new(SYMBOL_SIZE, SYMBOL_SIZE));
        painter.symbol(&mut canvas, symbol, symbol_place, palette.text);
    }
    let message_style = TextStyle::new(TEXT_SIZE, palette.text).align(Align::Center);
    let message_place = line(MESSAGE_CENTER_Y, MESSAGE_HEIGHT);
    painter
        .text
        .draw(&mut canvas, &content.message, message_place, message_style);
    Texture::new(&canvas)
}

impl PromptPicture {
    /// Shows the question around the middle of a part of the screen.
    pub fn paint(&mut self, content: Prompt, room: Size, painter: &mut Painter, scene: &mut Scene) {
        let center = Point::new((room.width / 2.0).round(), (room.height / 2.0).round());
        let rect = Rect::centered_at(center, PROMPT_SIZE);
        for (place, target) in buttons(&content) {
            scene.target(place.translated(rect.x, rect.y), target);
        }
        let texture = self.picture.get(content, |content| draw(content, painter));
        scene.picture(&texture, rect, 1.0);
    }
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
