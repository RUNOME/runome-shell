//! Draws the title bars of programs that have none of their own.

use std::collections::HashMap;

use rmutter::{FramePart, TITLE_BAR_HEIGHT, Texture, TitleBar, WindowId, title_buttons};
use rtk::{Align, Canvas, Color, Point, Rect, Size, TextStyle, Weight};

use crate::painter::{Cached, Look, Painter, TEXT_SIZE};

const CORNER_RADIUS: f32 = 15.0;
/// Empty space on both sides of the title.
const TITLE_MARGIN: f32 = 12.0;
/// Space below which a title is left out, because only its first letters would fit.
const MIN_TITLE_WIDTH: f32 = 40.0;
const SYMBOL_WIDTH: f32 = 1.6;
/// Distance from the middle of a button to the edge of its symbol.
const SYMBOL_REACH: f32 = 4.0;

#[derive(Default)]
pub struct TitleBars {
    pictures: HashMap<WindowId, Cached<(TitleBar, Look)>>,
}

impl TitleBars {
    pub fn picture(&mut self, title_bar: TitleBar, painter: &mut Painter) -> Texture {
        let look = painter.look;
        self.pictures
            .entry(title_bar.window)
            .or_default()
            .get((title_bar, look), |(title_bar, _)| draw(title_bar, painter))
    }

    /// Forgets the pictures of windows that are gone.
    pub fn keep(&mut self, is_open: impl Fn(WindowId) -> bool) {
        self.pictures.retain(|id, _| is_open(*id));
    }
}

fn draw(title_bar: &TitleBar, painter: &mut Painter) -> Texture {
    let palette = painter.palette();
    let height = TITLE_BAR_HEIGHT as f32;
    let mut canvas = painter.canvas(Size::new(title_bar.width, height));
    let radius = if title_bar.fills_area { 0.0 } else { CORNER_RADIUS };
    // The lower corners lie outside of the picture, so only the upper ones are round.
    let background = Rect::new(0.0, 0.0, title_bar.width, height + radius);
    canvas.fill_rounded(background, radius, palette.header_bar);
    let ink = if title_bar.is_active {
        palette.text
    } else {
        palette.dim_text
    };
    let buttons = title_buttons(title_bar.width, title_bar.can_resize);
    for (part, rect) in &buttons {
        let is_hovered = title_bar.hovered == Some(*part);
        let background = if is_hovered {
            palette.control_hover
        } else {
            palette.control
        };
        canvas.fill_circle(rect.center(), rect.width / 2.0, background);
        draw_symbol(&mut canvas, *part, rect.center(), ink);
    }
    let style = TextStyle::new(TEXT_SIZE, ink).weight(Weight::Bold).align(Align::Center);
    let text_width = painter.text.measure(&title_bar.title, style).width;
    let buttons_start = buttons.last().map_or(title_bar.width, |(_, rect)| rect.x);
    let room = title_room(title_bar.width, buttons_start, text_width);
    if room.width < MIN_TITLE_WIDTH {
        return Texture::new(&canvas);
    }
    painter.text.draw(&mut canvas, &title_bar.title, room, style);
    Texture::new(&canvas)
}

/// Returns where the title goes, which is the middle of the window unless a long title needs all the space.
fn title_room(width: f32, buttons_start: f32, text_width: f32) -> Rect {
    let height = TITLE_BAR_HEIGHT as f32;
    let end = buttons_start - TITLE_MARGIN;
    let margin = width - end;
    let centered = Rect::new(margin, 0.0, width - margin * 2.0, height);
    if text_width <= centered.width {
        return centered;
    }
    Rect::new(TITLE_MARGIN, 0.0, end - TITLE_MARGIN, height)
}

fn draw_symbol(canvas: &mut Canvas, part: FramePart, center: Point, ink: Color) {
    let at = |x: f32, y: f32| Point::new(center.x + x * SYMBOL_REACH, center.y + y * SYMBOL_REACH);
    match part {
        FramePart::Close => {
            canvas.stroke_lines(&[at(-1.0, -1.0), at(1.0, 1.0)], SYMBOL_WIDTH, ink);
            canvas.stroke_lines(&[at(-1.0, 1.0), at(1.0, -1.0)], SYMBOL_WIDTH, ink);
        }
        FramePart::Maximize => {
            let square = Rect::centered_at(center, Size::new(SYMBOL_REACH * 2.0, SYMBOL_REACH * 2.0));
            canvas.stroke_rounded(square, 0.0, SYMBOL_WIDTH, ink);
        }
        FramePart::Minimize => canvas.stroke_lines(&[at(-1.0, 1.0), at(1.0, 1.0)], SYMBOL_WIDTH, ink),
        FramePart::Title | FramePart::Border(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_titles_are_centered_and_long_ones_stay_clear_of_the_buttons() {
        let short = title_room(500.0, 390.0, 100.0);
        assert_eq!(short.center().x, 250.0);
        let long = title_room(500.0, 390.0, 900.0);
        assert_eq!(long.x, TITLE_MARGIN);
        assert_eq!(long.right(), 390.0 - TITLE_MARGIN);
    }
}
