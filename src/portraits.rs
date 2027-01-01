//! The pictures that people chose for their accounts.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{Receiver, channel},
    },
    thread,
};

use rmutter::Waker;
use rtk::{Canvas, Pixmap, Rect, icons::load_thumbnail};
use tracing::warn;

/// Where the system keeps the pictures, which everybody can read.
const FOLDER: &str = "/var/lib/AccountsService/icons";
/// Sharp enough for the large circle on dense screens.
const LONGEST_PX: u32 = 512;

/// A picture that several drawings share.
#[derive(Clone, Debug)]
pub struct Portrait(Arc<Pixmap>);

impl PartialEq for Portrait {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Portrait {
    /// Fills a square with the middle of the picture, cut to a circle.
    pub fn draw(&self, canvas: &mut Canvas, place: Rect) {
        let (width, height) = (self.0.width() as f32, self.0.height() as f32);
        let factor = place.width / width.min(height);
        let (width, height) = (width * factor, height * factor);
        let whole = Rect::centered_at(place.center(), rtk::Size::new(width, height));
        canvas.draw_rounded(place, place.width / 2.0, |part| part.draw_picture(&self.0, whole));
    }
}

/// Reads pictures on another thread, since a broken one must not hold up the screen.
#[derive(Default)]
pub struct Portraits {
    known: HashMap<String, Portrait>,
    found: Option<Receiver<(String, Portrait)>>,
}

impl Portraits {
    /// Starts to read the pictures of accounts, which are given with their files.
    pub fn load(files: Vec<(String, PathBuf)>, waker: Waker) -> Self {
        let (sender, found) = channel();
        let reading = thread::Builder::new().name("portraits".to_owned()).spawn(move || {
            for (account, file) in files {
                let portrait = load_thumbnail(&file, LONGEST_PX).map(|picture| Portrait(Arc::new(picture)));
                let Some(portrait) = portrait else {
                    continue;
                };
                if sender.send((account, portrait)).is_err() {
                    return;
                }
                waker.wake();
            }
        });
        if let Err(error) = reading {
            warn!(%error, "The pictures of the accounts cannot be read");
        }
        Self {
            known: HashMap::new(),
            found: Some(found),
        }
    }

    /// Starts to read the picture of one account from the usual place.
    pub fn of_account(account: &str, waker: Waker) -> Self {
        Self::load(vec![(account.to_owned(), Path::new(FOLDER).join(account))], waker)
    }

    /// Takes in the pictures that were read since the last time.
    pub fn refresh(&mut self) {
        if let Some(found) = &self.found {
            self.known.extend(found.try_iter());
        }
    }

    pub fn get(&self, account: &str) -> Option<&Portrait> {
        self.known.get(account)
    }
}

#[cfg(test)]
mod tests {
    use rtk::{Color, Size};

    use super::*;

    #[test]
    fn a_wide_picture_fills_the_circle() {
        let mut picture = Pixmap::new(4, 2).expect("the size is valid");
        picture.pixels_mut().fill(Color::WHITE.premultiplied());
        let mut canvas = Canvas::new(Size::new(10.0, 10.0), 1.0);
        Portrait(Arc::new(picture)).draw(&mut canvas, Rect::new(0.0, 0.0, 10.0, 10.0));
        let alpha = |x: usize, y: usize| canvas.pixels()[(y * 10 + x) * 4 + 3];
        assert_eq!(alpha(5, 5), u8::MAX);
        assert_eq!(alpha(5, 1), u8::MAX, "the picture reaches the edge");
        assert_eq!(alpha(0, 0), 0, "the corners are cut off");
    }
}
