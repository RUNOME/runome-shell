//! The question which part of the screen a picture shows.

use rmutter::Texture;
use rtk::{Align, Color, Point, Rect, Size, TextStyle};

use crate::{
    painter::{Cached, Look, Painter, TEXT_SIZE},
    scene::Scene,
    targets::Target,
};

/// A smaller area counts as a click that chooses nothing.
const SMALLEST_AREA: f32 = 8.0;
const BORDER_WIDTH: f32 = 2.0;
const SHADE_OPACITY: f32 = 0.5;
const HINT_SIZE: Size = Size::new(660.0, 44.0);
const HINT_BOTTOM: f32 = 80.0;

/// The question which part of the screen the user wants.
#[derive(Debug, Default)]
pub struct Chooser {
    /// Where the button went down while it is held.
    start: Option<Point>,
    area: Option<Rect>,
}

impl Chooser {
    /// Returns the chosen area, or nothing for the whole screen.
    pub fn area(&self) -> Option<Rect> {
        self.area
            .filter(|area| area.width >= SMALLEST_AREA && area.height >= SMALLEST_AREA)
    }

    pub fn press(&mut self, position: Point) {
        self.start = Some(position);
        self.area = None;
    }

    pub fn drag(&mut self, position: Point) {
        if let Some(start) = self.start {
            let corner = Point::new(start.x.min(position.x), start.y.min(position.y));
            let (width, height) = ((start.x - position.x).abs(), (start.y - position.y).abs());
            self.area = Some(Rect::new(corner.x, corner.y, width, height));
        }
    }

    pub fn release(&mut self) {
        self.start = None;
    }
}

#[derive(Default)]
pub struct ChooserPicture {
    hint: Cached<(Look, &'static str)>,
    line: Cached<Look>,
}

impl ChooserPicture {
    pub fn paint(
        &mut self,
        (chooser, hint): (&Chooser, &'static str),
        screen: Size,
        shade: Option<&Texture>,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        let hint = self.hint.get((painter.look, hint), |(_, hint)| {
            let palette = painter.dark_palette();
            let mut canvas = painter.canvas(HINT_SIZE);
            let rect = Rect::from_size(HINT_SIZE);
            canvas.fill_rounded(rect, HINT_SIZE.height / 2.0, palette.popover);
            let style = TextStyle::new(TEXT_SIZE, palette.text).align(Align::Center);
            painter.text.draw(&mut canvas, hint, rect, style);
            Texture::new(&canvas)
        });
        let hint_x = ((screen.width - HINT_SIZE.width) / 2.0).round();
        let hint_y = screen.height - HINT_BOTTOM - HINT_SIZE.height;
        if chooser.start.is_none() {
            let place = Rect::new(hint_x, hint_y, HINT_SIZE.width, HINT_SIZE.height);
            scene.picture(&hint, place, 1.0);
        }
        let whole = Rect::from_size(screen);
        scene.target(whole, Target::Surface);
        let Some(area) = chooser.area() else {
            if let Some(shade) = shade {
                scene.picture(shade, whole, SHADE_OPACITY);
            }
            return;
        };
        let line = self.line.get(painter.look, |_| {
            let size = Size::new(1.0, 1.0);
            let mut canvas = painter.canvas(size);
            canvas.fill(Rect::from_size(size), Color::WHITE);
            Texture::new(&canvas)
        });
        let outside = Rect::new(
            area.x - BORDER_WIDTH,
            area.y - BORDER_WIDTH,
            area.width + BORDER_WIDTH * 2.0,
            area.height + BORDER_WIDTH * 2.0,
        );
        for side in around(area, outside) {
            scene.picture(&line, side, 1.0);
        }
        for (side, shade) in around(outside, whole).into_iter().zip(shade.into_iter().cycle()) {
            scene.picture(shade, side, SHADE_OPACITY);
        }
    }
}

/// Returns the four parts of a rectangle that lie around another one.
fn around(inner: Rect, outer: Rect) -> [Rect; 4] {
    let height = |top: f32, bottom: f32| (bottom - top).max(0.0);
    [
        Rect::new(outer.x, outer.y, outer.width, height(outer.y, inner.y)),
        Rect::new(
            outer.x,
            inner.bottom(),
            outer.width,
            height(inner.bottom(), outer.bottom()),
        ),
        Rect::new(outer.x, inner.y, height(outer.x, inner.x), inner.height),
        Rect::new(
            inner.right(),
            inner.y,
            height(inner.right(), outer.right()),
            inner.height,
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_chooses_the_whole_screen() {
        let mut chooser = Chooser::default();
        chooser.press(Point::new(50.0, 50.0));
        chooser.drag(Point::new(10.0, 20.0));
        assert_eq!(chooser.area(), Some(Rect::new(10.0, 20.0, 40.0, 30.0)));
        chooser.press(Point::new(5.0, 5.0));
        chooser.release();
        assert_eq!(chooser.area(), None);
    }

    #[test]
    fn four_sides_fill_the_space_around_an_area() {
        let (inner, outer) = (Rect::new(10.0, 20.0, 30.0, 40.0), Rect::new(0.0, 0.0, 100.0, 100.0));
        let surface = |rect: &Rect| rect.width * rect.height;
        let sides: f32 = around(inner, outer).iter().map(surface).sum();
        assert_eq!(sides + surface(&inner), surface(&outer));
    }
}
