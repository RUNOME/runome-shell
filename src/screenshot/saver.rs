//! Saves pictures of the screen and reads colors from them.

use std::{
    fs, io,
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{Receiver, Sender, channel},
    },
    thread,
};

use futures::channel::oneshot;
use jiff::{Timestamp, ZonedDateTime};
use rmutter::{Picture, Waker};
use rtk::{Pixmap, Point, Rect, icons::encode_png, uri::file_uri};
use tracing::{error, info};

use crate::{
    notifications::{Action, DEFAULT_ACTION, Notification, Urgency},
    recording::{free_name, user_folder},
};

/// The longest side of the picture in the message.
const PREVIEW_PX: u32 = 96;
const PIXEL_BYTES: usize = 4;
/// A number no program gets, so a new message replaces the last one.
pub const NOTIFICATION_ID: u32 = u32::MAX;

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
        is_opaque: picture.is_opaque,
        pixels_rgba: rows.flat_map(|row| &row[columns.clone()]).copied().collect(),
    }
}

/// Returns pixels whose colors do not get darker the more see-through they are, which is how files keep them.
fn without_premultiplying(pixels_rgba: &[u8]) -> Vec<u8> {
    let (pixels, _) = pixels_rgba.as_chunks::<PIXEL_BYTES>();
    let plain = pixels.iter().flat_map(|[red, green, blue, opacity]| {
        let full = |part: u8| match *opacity {
            0 => 0,
            opacity => (u32::from(part) * u32::from(u8::MAX) / u32::from(opacity)).min(u32::from(u8::MAX)) as u8,
        };
        [full(*red), full(*green), full(*blue), *opacity]
    });
    plain.collect()
}

fn save(picture: Picture, area: Option<Rect>) -> io::Result<Saved> {
    let mut picture = cut(picture, area);
    if picture.is_opaque {
        for [_, _, _, opacity] in picture.pixels_rgba.as_chunks_mut::<PIXEL_BYTES>().0 {
            *opacity = u8::MAX;
        }
    } else {
        picture.pixels_rgba = without_premultiplying(&picture.pixels_rgba);
    }
    let png = encode_png(&picture.pixels_rgba, picture.width_px, picture.height_px).map_err(io::Error::other)?;
    let folder = user_folder("XDG_PICTURES_DIR", "Pictures")?.join("Screenshots");
    fs::create_dir_all(&folder)?;
    let name = ZonedDateTime::now().strftime("Screenshot From %Y-%m-%d %H-%M-%S");
    let file = free_name(&folder, &name.to_string(), "png")?;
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

    /// Saves a picture for the user, who hears of it later.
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

    /// Reports why there is no picture.
    pub fn refuse(&self, reason: &'static str, waker: Waker) {
        if self.sender.send(Err(io::Error::other(reason))).is_ok() {
            waker.wake();
        }
    }

    /// Saves a picture for a program, which gets the address of the file.
    pub fn save_for(answer: oneshot::Sender<String>, picture: Picture, area: Option<Rect>) {
        let started = thread::Builder::new()
            .name("screenshot".to_owned())
            .spawn(move || match save(picture, area) {
                Ok(saved) if answer.send(file_uri(&saved.file)).is_err() => {
                    info!("The program does not want the picture anymore");
                }
                Ok(_) => {}
                Err(error) => error!(%error, "A picture for a program could not be saved"),
            });
        if let Err(error) = started {
            error!(%error, "A picture for a program could not be saved");
        }
    }

    pub fn result(&self) -> Option<io::Result<Saved>> {
        self.results.try_recv().ok()
    }
}

/// The part of a color between none and all of it.
pub type ColorParts = (f64, f64, f64);

/// Returns the color at a position of the desktop.
pub fn color_at(picture: &Picture, position: Point) -> Option<ColorParts> {
    let offset = |value: f32, start: i32| ((f64::from(value) - f64::from(start)) * picture.scale).floor();
    let (x, y) = (
        offset(position.x, picture.area.loc.x),
        offset(position.y, picture.area.loc.y),
    );
    let is_inside = |value: f64, length: u32| (0.0..f64::from(length)).contains(&value);
    if !is_inside(x, picture.width_px) || !is_inside(y, picture.height_px) {
        return None;
    }
    let index = (y as usize * picture.width_px as usize + x as usize) * PIXEL_BYTES;
    let [red, green, blue] = picture.pixels_rgba.get(index..)?.first_chunk()?;
    let part = |value: &u8| f64::from(*value) / f64::from(u8::MAX);
    Some((part(red), part(green), part(blue)))
}

/// Returns the message that tells the user where the picture is.
pub fn notification(result: &mut io::Result<Saved>) -> Notification {
    let mut actions = Vec::new();
    let (title, body, image) = match result {
        Ok(saved) => {
            actions.push(Action {
                key: DEFAULT_ACTION.to_owned(),
                label: String::new(),
            });
            (
                "Screenshot Captured",
                "You can paste the image from the clipboard".to_owned(),
                saved.preview.take(),
            )
        }
        Err(error) => ("The Screenshot Was Not Saved", error.to_string(), None),
    };
    Notification {
        id: NOTIFICATION_ID,
        app_name: "Screen Capture".to_owned(),
        app_id: None,
        icon: "applets-screenshooter".to_owned(),
        image: image.map(Arc::new),
        title: title.to_owned(),
        body,
        actions,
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
            is_opaque: true,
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
    fn see_through_colors_keep_their_brightness() {
        let pixels = [[100, 50, 0, 100], [8, 8, 8, 0], [1, 2, 3, 255]].concat();
        let plain = [[255, 127, 0, 100], [0, 0, 0, 0], [1, 2, 3, 255]].concat();
        assert_eq!(without_premultiplying(&pixels), plain);
    }

    #[test]
    fn a_color_is_read_where_the_user_clicked() {
        let picture = numbered(4, 4, 2.0);
        let part = |number: f64| number / f64::from(u8::MAX);
        let color = color_at(&picture, Point::new(START + 1.4, 0.6));
        assert_eq!(color, Some((part(6.0), part(6.0), part(6.0))));
        assert_eq!(color_at(&picture, Point::new(START - 1.0, 0.0)), None);
        assert_eq!(color_at(&picture, Point::new(START, 2.0)), None);
    }
}
