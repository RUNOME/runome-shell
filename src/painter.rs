//! Draws the pieces of the desktop.

use rlibadwaita::{Accent, ColorScheme, Palette};
use rmutter::Texture;
use rtk::{Align, Canvas, Color, IconLoader, Point, Rect, Size, TextEngine, TextStyle, Weight};

pub const TEXT_SIZE: f32 = 14.7;
pub const SMALL_TEXT_SIZE: f32 = 13.0;

/// Remembers a picture for as long as what it shows stays the same.
pub struct Cached<K> {
    entry: Option<(K, Texture)>,
}

impl<K> Default for Cached<K> {
    fn default() -> Self {
        Self { entry: None }
    }
}

impl<K: PartialEq> Cached<K> {
    pub fn get(&mut self, key: K, draw: impl FnOnce(&K) -> Texture) -> Texture {
        if let Some((old, texture)) = &self.entry
            && *old == key
        {
            return texture.clone();
        }
        let texture = draw(&key);
        self.entry = Some((key, texture.clone()));
        texture
    }
}

/// What makes every picture out of date when it changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub scheme: ColorScheme,
    pub accent: Accent,
    pub scale: f32,
}

pub struct Painter {
    pub text: TextEngine,
    pub icons: IconLoader,
    pub look: Look,
}

impl Painter {
    pub fn new() -> Self {
        Self {
            text: TextEngine::new(),
            icons: IconLoader::new(),
            look: Look {
                scheme: ColorScheme::Dark,
                accent: Accent::default(),
                scale: 1.0,
            },
        }
    }

    pub fn palette(&self) -> Palette {
        Palette::new(self.look.scheme, self.look.accent)
    }

    /// Returns the colors of the panel and the overview, which are always dark.
    pub fn dark_palette(&self) -> Palette {
        Palette::new(ColorScheme::Dark, self.look.accent)
    }

    pub fn canvas(&self, size: Size) -> Canvas {
        Canvas::new(size, self.look.scale)
    }

    fn size_px(&self, size: f32) -> u32 {
        (size * self.look.scale).round().max(1.0) as u32
    }

    /// Draws a full color icon, or a plain tile when there is none.
    pub fn icon(&mut self, canvas: &mut Canvas, names: &[&str], rect: Rect) {
        let size_px = self.size_px(rect.width);
        let picture = names.iter().find_map(|name| self.icons.icon(name, size_px));
        match picture {
            Some(picture) => canvas.draw_picture(&picture, rect),
            None => canvas.fill_rounded(rect, rect.width / 5.0, Color::from_rgb(0x77_76_7b)),
        }
    }

    /// Draws a one color symbol.
    pub fn symbol(&mut self, canvas: &mut Canvas, name: &str, rect: Rect, color: Color) {
        let size_px = self.size_px(rect.width);
        if let Some(picture) = self.icons.symbol(name, size_px, color) {
            canvas.draw_picture(&picture, rect);
        }
    }

    /// Draws the first symbol or icon that is installed.
    pub fn first_symbol(&mut self, canvas: &mut Canvas, names: &[impl AsRef<str>], rect: Rect, color: Color) {
        let size_px = self.size_px(rect.width);
        let found = names.iter().map(AsRef::as_ref).find_map(|name| match name {
            name if name.ends_with("-symbolic") => self.icons.symbol(name, size_px, color),
            name => self.icons.icon(name, size_px),
        });
        if let Some(picture) = found {
            canvas.draw_picture(&picture, rect);
        }
    }

    /// Draws a pill with one line of text.
    pub fn label(&mut self, text: &str, max_width: f32) -> (Texture, Size) {
        const PADDING: Size = Size::new(14.0, 6.0);
        const BACKGROUND_OPACITY: f32 = 0.85;
        let style = TextStyle::new(SMALL_TEXT_SIZE, Color::WHITE).weight(Weight::Bold);
        let text_size = self.text.measure(text, style);
        let width = text_size.width.min(max_width - PADDING.width * 2.0);
        let size = Size::new(width + PADDING.width * 2.0, text_size.height + PADDING.height * 2.0);
        let mut canvas = self.canvas(size);
        let rect = Rect::from_size(size);
        canvas.fill_rounded(
            rect,
            size.height / 2.0,
            Color::from_rgb(0x1e_1e_20).with_opacity(BACKGROUND_OPACITY),
        );
        let text_rect = Rect::new(PADDING.width, 0.0, width, size.height);
        self.text.draw(&mut canvas, text, text_rect, style.align(Align::Center));
        (Texture::new(&canvas), size)
    }

    /// Draws an application icon with its name below, as shown in the grid and the results.
    pub fn app_tile(&mut self, name: &str, icon: &str, size: Size, is_highlighted: bool) -> Texture {
        self.tile(name, size, is_highlighted, |painter, canvas, place| {
            painter.icon(canvas, &[icon, "application-x-executable"], place);
        })
    }

    /// Draws a folder of applications with small pictures of the first ones.
    pub fn folder_tile(&mut self, name: &str, icons: &[&str], size: Size, is_highlighted: bool) -> Texture {
        const RADIUS: f32 = 20.0;
        const MARGIN: f32 = 8.0;
        const ICON_SIZE: f32 = 28.0;
        const COLUMNS: usize = 2;
        self.tile(name, size, is_highlighted, |painter, canvas, place| {
            canvas.fill_rounded(place, RADIUS, painter.dark_palette().control_hover);
            let inside = place.inset(MARGIN);
            let cell = inside.width / COLUMNS as f32;
            for (number, icon) in icons.iter().take(COLUMNS * COLUMNS).enumerate() {
                let (column, row) = ((number % COLUMNS) as f32, (number / COLUMNS) as f32);
                let center = Point::new(inside.x + (column + 0.5) * cell, inside.y + (row + 0.5) * cell);
                let place = Rect::centered_at(center, Size::new(ICON_SIZE, ICON_SIZE));
                painter.icon(canvas, &[icon, "application-x-executable"], place);
            }
        })
    }

    fn tile(
        &mut self,
        name: &str,
        size: Size,
        is_highlighted: bool,
        draw_icon: impl FnOnce(&mut Self, &mut Canvas, Rect),
    ) -> Texture {
        const ICON_SIZE: f32 = 80.0;
        const TOP_PADDING: f32 = 10.0;
        const RADIUS: f32 = 16.0;
        const NAME_MARGIN: f32 = 6.0;
        let palette = self.dark_palette();
        let mut canvas = self.canvas(size);
        if is_highlighted {
            canvas.fill_rounded(Rect::from_size(size), RADIUS, palette.control);
        }
        let icon_center = Point::new(size.width / 2.0, TOP_PADDING + ICON_SIZE / 2.0);
        let icon_rect = Rect::centered_at(icon_center, Size::new(ICON_SIZE, ICON_SIZE));
        draw_icon(self, &mut canvas, icon_rect);
        let name_rect = Rect::new(
            NAME_MARGIN,
            icon_rect.bottom(),
            size.width - NAME_MARGIN * 2.0,
            size.height - icon_rect.bottom(),
        );
        let style = TextStyle::new(SMALL_TEXT_SIZE, palette.text).align(Align::Center);
        self.text.draw(&mut canvas, name, name_rect, style);
        Texture::new(&canvas)
    }

    /// Draws the surface of a menu.
    pub fn popover(&self, size: Size, radius: f32) -> Canvas {
        let palette = self.palette();
        let mut canvas = self.canvas(size);
        let rect = Rect::from_size(size);
        canvas.fill_rounded(rect, radius, palette.popover);
        canvas.stroke_rounded(rect, radius, 1.0, palette.popover_border);
        canvas
    }
}
