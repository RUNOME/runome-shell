//! The application switcher shown while Alt is held.

use rmutter::{Texture, WindowId};
use rtk::{Align, Point, Rect, Size, TextStyle, Weight};

use crate::{
    painter::{Cached, Look, Painter, TEXT_SIZE},
    scene::Scene,
};

const ICON_SIZE: f32 = 96.0;
const TILE_PADDING: f32 = 12.0;
const PADDING: f32 = 18.0;
const NAME_HEIGHT: f32 = 30.0;
const RADIUS: f32 = 32.0;
const TILE_RADIUS: f32 = 18.0;
/// Share of the screen width the switcher may take.
const MAX_WIDTH_SHARE: f32 = 0.9;

/// One application and the window it was last used in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SwitcherItem {
    pub window: WindowId,
    pub name: String,
    pub icon: String,
}

#[derive(Clone, Debug, PartialEq)]
struct Content {
    look: Look,
    items: Vec<SwitcherItem>,
    selected: usize,
    icon_size: f32,
}

#[derive(Default)]
pub struct Switcher {
    items: Vec<SwitcherItem>,
    selected: usize,
    picture: Cached<Content>,
}

impl Switcher {
    pub fn is_open(&self) -> bool {
        !self.items.is_empty()
    }

    /// Opens the switcher on the application used before the current one.
    pub fn open(&mut self, items: Vec<SwitcherItem>, is_backward: bool) {
        self.items = items;
        self.selected = 0;
        self.step(is_backward);
    }

    pub fn step(&mut self, is_backward: bool) {
        let count = self.items.len();
        if count == 0 {
            return;
        }
        let step = if is_backward { count - 1 } else { 1 };
        self.selected = (self.selected + step) % count;
    }

    /// Closes the switcher and returns the chosen window.
    pub fn finish(&mut self) -> Option<WindowId> {
        let chosen = self.items.get(self.selected).map(|item| item.window);
        self.items.clear();
        chosen
    }

    pub fn paint(&mut self, screen: Size, painter: &mut Painter, scene: &mut Scene) {
        if !self.is_open() {
            return;
        }
        let count = self.items.len() as f32;
        let room = (screen.width * MAX_WIDTH_SHARE - PADDING * 2.0) / count - TILE_PADDING * 2.0;
        let icon_size = ICON_SIZE.min(room.floor());
        let tile = icon_size + TILE_PADDING * 2.0;
        let size = Size::new(tile * count + PADDING * 2.0, tile + PADDING * 2.0 + NAME_HEIGHT);
        let content = Content {
            look: painter.look,
            items: self.items.clone(),
            selected: self.selected,
            icon_size,
        };
        let texture = self.picture.get(content, |content| draw(content, size, painter));
        let center = Point::new(screen.width / 2.0, screen.height / 2.0);
        scene.picture(&texture, Rect::centered_at(center, size), 1.0);
    }
}

fn draw(content: &Content, size: Size, painter: &mut Painter) -> Texture {
    let palette = painter.palette();
    let mut canvas = painter.popover(size, RADIUS);
    let tile = content.icon_size + TILE_PADDING * 2.0;
    for (index, item) in content.items.iter().enumerate() {
        let rect = Rect::new(PADDING + index as f32 * tile, PADDING, tile, tile);
        if index == content.selected {
            canvas.fill_rounded(rect, TILE_RADIUS, palette.control_hover);
            let style = TextStyle::new(TEXT_SIZE, palette.text)
                .weight(Weight::Bold)
                .align(Align::Center);
            let name = Rect::new(
                PADDING,
                rect.bottom(),
                size.width - PADDING * 2.0,
                NAME_HEIGHT + PADDING / 2.0,
            );
            painter.text.draw(&mut canvas, &item.name, name, style);
        }
        painter.icon(
            &mut canvas,
            &[&item.icon, "application-x-executable"],
            rect.inset(TILE_PADDING),
        );
    }
    Texture::new(&canvas)
}
