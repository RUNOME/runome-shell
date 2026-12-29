//! Pictures of the screen, a part of it or a window.

use std::{
    env, fs, io,
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{Receiver, Sender, channel},
    },
    thread,
};

use jiff::{Timestamp, ZonedDateTime};
use rmutter::{Picture, Texture, Waker};
use rtk::{Align, Color, Pixmap, Point, Rect, Size, TextStyle, icons::encode_png};
use tracing::error;

use crate::{
    notifications::{Notification, Urgency},
    painter::{Cached, Look, Painter, TEXT_SIZE},
    scene::Scene,
    targets::Target,
};

/// A smaller area counts as a click that chooses nothing.
const SMALLEST_AREA: f32 = 8.0;
const BORDER_WIDTH: f32 = 2.0;
const SHADE_OPACITY: f32 = 0.5;
const HINT_SIZE: Size = Size::new(520.0, 44.0);
const HINT_BOTTOM: f32 = 80.0;
/// The longest side of the picture in the message.
const PREVIEW_PX: u32 = 96;
const PIXEL_BYTES: usize = 4;
const HINT: &str = "Drag to choose an area, then press Enter. Esc cancels.";
/// A number no program gets, so a new message replaces the last one.
const NOTIFICATION_ID: u32 = u32::MAX;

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
    hint: Cached<Look>,
    line: Cached<Look>,
}

impl ChooserPicture {
    pub fn paint(
        &mut self,
        chooser: &Chooser,
        screen: Size,
        shade: &Texture,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        let hint = self.hint.get(painter.look, |_| {
            let palette = painter.dark_palette();
            let mut canvas = painter.canvas(HINT_SIZE);
            let rect = Rect::from_size(HINT_SIZE);
            canvas.fill_rounded(rect, HINT_SIZE.height / 2.0, palette.popover);
            let style = TextStyle::new(TEXT_SIZE, palette.text).align(Align::Center);
            painter.text.draw(&mut canvas, HINT, rect, style);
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
            scene.picture(shade, whole, SHADE_OPACITY);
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
        for side in around(outside, whole) {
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

/// A picture that was saved.
pub struct Saved {
    pub file: PathBuf,
    pub png: Arc<Vec<u8>>,
    preview: Option<Pixmap>,
}

/// Saves pictures in the background.
pub struct Saver {
    results: Receiver<io::Result<Saved>>,
    sender: Sender<io::Result<Saved>>,
}

/// Keeps the part of a picture inside of an area of the desktop.
fn cut(picture: Picture, area: Option<Rect>) -> Picture {
    let Some(area) = area else {
        return picture;
    };
    let scale = picture.scale as f32;
    let area = area.translated(-picture.area.loc.x as f32, -picture.area.loc.y as f32);
    let limited = |value: f32, most: u32| ((value * scale).round().max(0.0) as u32).min(most);
    let (left, right) = (
        limited(area.x, picture.width_px),
        limited(area.right(), picture.width_px),
    );
    let (top, bottom) = (
        limited(area.y, picture.height_px),
        limited(area.bottom(), picture.height_px),
    );
    if left >= right || top >= bottom {
        return picture;
    }
    let row_bytes = picture.width_px as usize * PIXEL_BYTES;
    let rows = picture.pixels_rgba.chunks_exact(row_bytes);
    let columns = left as usize * PIXEL_BYTES..right as usize * PIXEL_BYTES;
    let rows = rows.skip(top as usize).take((bottom - top) as usize);
    Picture {
        width_px: right - left,
        height_px: bottom - top,
        area: picture.area,
        scale: picture.scale,
        pixels_rgba: rows.flat_map(|row| &row[columns.clone()]).copied().collect(),
    }
}

/// Returns the folder the user keeps pictures in.
fn pictures_folder() -> io::Result<PathBuf> {
    let home = env::var_os("HOME").ok_or_else(|| io::Error::other("the home folder is not known"))?;
    let home = PathBuf::from(home);
    let config = env::var_os("XDG_CONFIG_HOME").map_or_else(|| home.join(".config"), PathBuf::from);
    let folders = fs::read_to_string(config.join("user-dirs.dirs")).unwrap_or_default();
    let named = folders
        .lines()
        .find_map(|line| line.trim().strip_prefix("XDG_PICTURES_DIR="));
    let named = named.map(|name| name.trim_matches('"'));
    Ok(match named {
        Some(name) => match name.strip_prefix("$HOME/") {
            Some(inside) => home.join(inside),
            None => PathBuf::from(name),
        },
        None => home.join("Pictures"),
    })
}

fn save(picture: Picture, area: Option<Rect>) -> io::Result<Saved> {
    let mut picture = cut(picture, area);
    // The desktop has nothing behind it, so no part of the picture is see-through.
    for [_, _, _, opacity] in picture.pixels_rgba.as_chunks_mut::<PIXEL_BYTES>().0 {
        *opacity = u8::MAX;
    }
    let png = encode_png(&picture.pixels_rgba, picture.width_px, picture.height_px).map_err(io::Error::other)?;
    let folder = pictures_folder()?.join("Screenshots");
    fs::create_dir_all(&folder)?;
    let name = ZonedDateTime::now().strftime("Screenshot From %Y-%m-%d %H-%M-%S");
    let file = (1..)
        .map(|number| match number {
            1 => folder.join(format!("{name}.png")),
            _ => folder.join(format!("{name} ({number}).png")),
        })
        .find(|file| !file.exists())
        .ok_or_else(|| io::Error::other("there is no free name"))?;
    fs::write(&file, &png)?;
    let preview = rtk::icons::load_thumbnail(&file, PREVIEW_PX);
    Ok(Saved {
        file,
        png: Arc::new(png),
        preview,
    })
}

impl Saver {
    pub fn new() -> Self {
        let (sender, results) = channel();
        Self { results, sender }
    }

    pub fn save(&self, picture: Picture, area: Option<Rect>, waker: Waker) {
        let sender = self.sender.clone();
        let started = thread::Builder::new().name("screenshot".to_owned()).spawn(move || {
            if sender.send(save(picture, area)).is_ok() {
                waker.wake();
            }
        });
        if let Err(error) = started {
            error!(%error, "A picture of the screen could not be saved");
        }
    }

    pub fn result(&self) -> Option<io::Result<Saved>> {
        self.results.try_recv().ok()
    }
}

/// Returns the message that tells the user where the picture is.
pub fn notification(result: &mut io::Result<Saved>) -> Notification {
    let (title, body, image) = match result {
        Ok(saved) => {
            let name = saved
                .file
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            (
                "Screenshot Saved",
                format!("{name} is in Pictures and on the clipboard."),
                saved.preview.take(),
            )
        }
        Err(error) => ("The Screenshot Was Not Saved", error.to_string(), None),
    };
    Notification {
        id: NOTIFICATION_ID,
        app_name: "Screenshot".to_owned(),
        app_id: None,
        icon: "applets-screenshooter".to_owned(),
        image: image.map(Arc::new),
        title: title.to_owned(),
        body,
        actions: Vec::new(),
        urgency: Urgency::Normal,
        is_transient: false,
        is_resident: false,
        arrived: Timestamp::now(),
    }
}

#[cfg(test)]
mod tests {
    use rmutter::Rectangle;

    use super::*;

    /// Where the screen of the test pictures starts.
    const START: f32 = 100.0;

    fn numbered(width_px: u32, height_px: u32, scale: f64) -> Picture {
        let count = (width_px * height_px) as u8;
        Picture {
            area: Rectangle::new((START as i32, 0).into(), Default::default()),
            scale,
            width_px,
            height_px,
            pixels_rgba: (0..count).flat_map(|number| [number; 4]).collect(),
        }
    }

    #[test]
    fn an_area_is_cut_out_in_real_pixels() {
        let part = cut(numbered(6, 4, 2.0), Some(Rect::new(START + 0.5, 1.0, 1.0, 0.5)));
        assert_eq!((part.width_px, part.height_px), (2, 1));
        assert_eq!(part.pixels_rgba, [[13; 4], [14; 4]].concat());
    }

    #[test]
    fn areas_beyond_the_screen_are_limited() {
        let part = cut(numbered(4, 4, 1.0), Some(Rect::new(START - 5.0, 2.0, 100.0, 100.0)));
        assert_eq!((part.width_px, part.height_px), (4, 2));
        let nothing = cut(numbered(4, 4, 1.0), Some(Rect::new(START + 9.0, 9.0, 1.0, 1.0)));
        assert_eq!(nothing, numbered(4, 4, 1.0));
    }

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
