//! The wallpaper and what is behind the overview.

use std::{collections::HashMap, path::PathBuf};

use rlibadwaita::draw_dunes;
use rmutter::Texture;
use rtk::{Canvas, Color, Pixmap, Rect, Size, icons::load_bitmap};
use runome_settings_daemon::settings;

use crate::painter::{Cached, Look, Painter};

/// Corner radius of a workspace at full size.
const WORKSPACE_RADIUS: f32 = 30.0;
const DESKTOP_COLOR: Color = Color::from_rgb(0x3d_3d_42);
pub const OVERVIEW_COLOR: Color = Color::from_rgb(0x26_26_2a);

/// What is drawn behind the windows.
enum Motif {
    Dunes,
    Color,
    Picture(Pixmap),
}

pub struct Background {
    motif: Motif,
    /// What the motif was made from.
    chosen: Chosen,
    square: Cached<(Look, Size)>,
    /// The pictures on the other screens, by where they start and whether their corners are round.
    elsewhere: HashMap<(i32, i32, bool), Cached<(Look, Size)>>,
    rounded: Cached<(Look, Size)>,
    backdrop: Texture,
    shade: Texture,
}

/// What the user wants to see behind the windows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Chosen {
    /// The drawing that comes with the desktop.
    Standard,
    Plain,
    Picture(PathBuf),
}

impl From<settings::Background<'_>> for Chosen {
    fn from(background: settings::Background) -> Self {
        match background {
            settings::Background::Standard => Self::Standard,
            settings::Background::Plain => Self::Plain,
            settings::Background::Picture(file) => Self::Picture(file.to_owned()),
        }
    }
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
    pub fn new(chosen: Chosen) -> Self {
        let motif = match &chosen {
            Chosen::Plain => Motif::Color,
            Chosen::Standard => Motif::Dunes,
            // A picture that was deleted leaves no gray screen behind.
            Chosen::Picture(file) => load_bitmap(file).map_or(Motif::Dunes, Motif::Picture),
        };
        Self {
            motif,
            chosen,
            square: Cached::default(),
            elsewhere: HashMap::new(),
            rounded: Cached::default(),
            backdrop: plain(OVERVIEW_COLOR),
            shade: plain(Color::BLACK),
        }
    }

    /// Changes what is shown unless it is already in use.
    pub fn show(&mut self, chosen: Chosen) {
        if self.chosen != chosen {
            *self = Self::new(chosen);
        }
    }

    pub fn wallpaper(&mut self, screen: Size, has_round_corners: bool, painter: &Painter) -> Texture {
        let (cache, radius) = if has_round_corners {
            (&mut self.rounded, WORKSPACE_RADIUS)
        } else {
            (&mut self.square, 0.0)
        };
        let motif = &self.motif;
        cache.get((painter.look, screen), |_| draw(motif, screen, radius, painter))
    }

    /// Returns the picture for a screen without the panel.
    pub fn wallpaper_elsewhere(&mut self, screen: Rect, has_round_corners: bool, painter: &Painter) -> Texture {
        let motif = &self.motif;
        let radius = if has_round_corners { WORKSPACE_RADIUS } else { 0.0 };
        self.elsewhere
            .entry((screen.x as i32, screen.y as i32, has_round_corners))
            .or_default()
            .get((painter.look, screen.size()), |_| {
                draw(motif, screen.size(), radius, painter)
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

fn draw(motif: &Motif, screen: Size, radius: f32, painter: &Painter) -> Texture {
    let mut canvas = painter.canvas(screen);
    let area = Rect::from_size(screen);
    match motif {
        Motif::Picture(picture) => {
            let size = Size::new(picture.width() as f32, picture.height() as f32);
            canvas.draw_picture(picture, covering(size, screen));
        }
        Motif::Dunes => draw_dunes(&mut canvas, area, painter.look.scheme),
        Motif::Color => canvas.fill(area, DESKTOP_COLOR),
    }
    canvas.clip_corners(radius);
    Texture::new(&canvas)
}

/// Draws a small picture of one color, to be stretched over an area.
pub fn plain(color: Color) -> Texture {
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
