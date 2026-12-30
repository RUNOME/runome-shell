//! The wallpaper and what is behind the overview.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use rmutter::Texture;
use rtk::Pixmap;
use rtk::{Canvas, Color, Rect, Size, icons::load_bitmap};

use crate::painter::{Cached, Look, Painter};

/// Corner radius of a workspace at full size.
const WORKSPACE_RADIUS: f32 = 30.0;
const DESKTOP_COLOR: Color = Color::from_rgb(0x3d_3d_42);
pub const OVERVIEW_COLOR: Color = Color::from_rgb(0x26_26_2a);

pub struct Background {
    picture: Option<Pixmap>,
    file: Option<PathBuf>,
    square: Cached<(Look, Size)>,
    /// The pictures on the other screens, by where they start and whether their corners are round.
    elsewhere: HashMap<(i32, i32, bool), Cached<(Look, Size)>>,
    rounded: Cached<(Look, Size)>,
    backdrop: Texture,
    shade: Texture,
}

/// Returns the rectangle a picture needs to cover an area without being stretched.
fn covering(picture: Size, area: Size) -> Rect {
    let factor = (area.width / picture.width).max(area.height / picture.height);
    Rect::centered_at(
        Rect::from_size(area).center(),
        Size::new(picture.width * factor, picture.height * factor),
    )
}

impl Background {
    /// Uses a picture file, or a plain color without one.
    pub fn new(file: Option<&Path>) -> Self {
        Self {
            picture: file.and_then(load_bitmap),
            file: file.map(Path::to_owned),
            square: Cached::default(),
            elsewhere: HashMap::new(),
            rounded: Cached::default(),
            backdrop: plain(OVERVIEW_COLOR),
            shade: plain(Color::BLACK),
        }
    }

    /// Changes the picture unless it is already in use.
    pub fn set_file(&mut self, file: Option<&Path>) {
        if self.file.as_deref() != file {
            *self = Self::new(file);
        }
    }

    pub fn wallpaper(&mut self, screen: Size, has_round_corners: bool, painter: &Painter) -> Texture {
        let (cache, radius) = if has_round_corners {
            (&mut self.rounded, WORKSPACE_RADIUS)
        } else {
            (&mut self.square, 0.0)
        };
        let picture = self.picture.as_ref();
        cache.get((painter.look, screen), |_| draw(picture, screen, radius, painter))
    }

    /// Returns the picture for a screen without the panel.
    pub fn wallpaper_elsewhere(&mut self, screen: Rect, has_round_corners: bool, painter: &Painter) -> Texture {
        let picture = self.picture.as_ref();
        let radius = if has_round_corners { WORKSPACE_RADIUS } else { 0.0 };
        self.elsewhere
            .entry((screen.x as i32, screen.y as i32, has_round_corners))
            .or_default()
            .get((painter.look, screen.size()), |_| {
                draw(picture, screen.size(), radius, painter)
            })
    }

    pub fn backdrop(&self) -> Texture {
        self.backdrop.clone()
    }

    /// Returns what darkens everything behind a question.
    pub fn shade(&self) -> Texture {
        self.shade.clone()
    }
}

fn draw(picture: Option<&Pixmap>, screen: Size, radius: f32, painter: &Painter) -> Texture {
    let mut canvas = painter.canvas(screen);
    match picture {
        Some(picture) => {
            let size = Size::new(picture.width() as f32, picture.height() as f32);
            canvas.draw_picture(picture, covering(size, screen));
        }
        None => canvas.fill(Rect::from_size(screen), DESKTOP_COLOR),
    }
    canvas.clip_corners(radius);
    Texture::new(&canvas)
}

/// Draws a small picture of one color, to be stretched over an area.
fn plain(color: Color) -> Texture {
    let size = Size::new(1.0, 1.0);
    let mut canvas = Canvas::new(size, 1.0);
    canvas.fill(Rect::from_size(size), color);
    Texture::new(&canvas)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_cover_the_screen_without_stretching() {
        let rect = covering(Size::new(100.0, 100.0), Size::new(200.0, 100.0));
        assert_eq!(rect, Rect::new(0.0, -50.0, 200.0, 200.0));
    }
}
