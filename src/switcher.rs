//! The switcher shown while Alt or Super is held, for windows, screens, keyboard layouts and parts of the desktop.

use rmutter::{Texture, WindowId};
use rtk::{Align, Point, Rect, Size, TextStyle, Weight};

use crate::{
    painter::{Cached, Look, Painter, TEXT_SIZE},
    scene::Scene,
    screen_use::ScreenUse,
    shell::shortcuts::DesktopPart,
};

const ICON_SIZE: f32 = 96.0;
const TILE_PADDING: f32 = 12.0;
const PADDING: f32 = 18.0;
const NAME_HEIGHT: f32 = 30.0;
const RADIUS: f32 = 32.0;
/// Share of a tile that letters take instead of a picture.
const LETTERS_SHARE: f32 = 0.4;
const TILE_RADIUS: f32 = 18.0;
/// Share of the screen width the switcher may take.
const MAX_WIDTH_SHARE: f32 = 0.9;

/// What the user can switch to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    /// An application, by the window it was last used in.
    Window(WindowId),
    Screens(ScreenUse),
    Layout(String),
    Part(DesktopPart),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ItemPicture {
    Icon(String),
    Symbol(&'static str),
    Letters(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SwitcherItem {
    pub choice: Choice,
    pub name: String,
    pub picture: ItemPicture,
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

    /// Returns whether the open items are of the same kind as another one.
    pub fn has_kind_of(&self, other: Option<&SwitcherItem>) -> bool {
        let kind = |item: &SwitcherItem| std::mem::discriminant(&item.choice);
        self.is_open() && self.items.first().map(kind) == other.map(kind)
    }

    /// Opens the switcher on the item next to the current one.
    pub fn open(&mut self, items: Vec<SwitcherItem>, current: usize, is_backward: bool) {
        self.items = items;
        self.selected = current;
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

    /// Returns what the switcher is at while it is open.
    pub fn selected(&self) -> Option<&SwitcherItem> {
        self.items.get(self.selected)
    }

    /// Closes the switcher and returns what was chosen.
    pub fn finish(&mut self) -> Option<Choice> {
        let chosen = self.items.get(self.selected).map(|item| item.choice.clone());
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
        let place = rect.inset(TILE_PADDING);
        match &item.picture {
            ItemPicture::Icon(icon) => painter.icon(&mut canvas, &[icon, "application-x-executable"], place),
            ItemPicture::Symbol(symbol) => {
                painter.symbol(&mut canvas, symbol, place.inset(place.width / 4.0), palette.text);
            }
            ItemPicture::Letters(letters) => {
                let style = TextStyle::new(place.height * LETTERS_SHARE, palette.text)
                    .weight(Weight::Bold)
                    .align(Align::Center);
                painter.text.draw(&mut canvas, letters, place, style);
            }
        }
    }
    Texture::new(&canvas)
}
