//! Hands the newest picture from the desktop to the thread that sends it, without either waiting for the other.

use std::{
    mem,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

use pipewire::channel::Sender;
use rmutter::{Frame, FrameSink};

/// What the thread of a stream is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// A new picture waits.
    Frame,
    Stop,
}

#[derive(Debug, Default)]
pub struct SharedPicture {
    pub size_px: (u32, u32),
    pub pixels_rgba: Vec<u8>,
}

/// The place where one picture waits, which a newer one replaces.
#[derive(Debug, Default)]
pub struct Exchange {
    waiting: Mutex<(SharedPicture, bool)>,
    is_watched: AtomicBool,
}

impl Exchange {
    /// Leaves a new picture and gets an old one back, whose memory can be used again.
    fn put(&self, picture: &mut SharedPicture) {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        mem::swap(&mut waiting.0, picture);
        waiting.1 = true;
    }

    /// Takes the picture that waits and returns whether it is a new one.
    pub fn take(&self, picture: &mut SharedPicture) -> bool {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        let is_new = mem::take(&mut waiting.1);
        if is_new {
            mem::swap(&mut waiting.0, picture);
        }
        is_new
    }

    pub fn set_watched(&self, is_watched: bool) {
        self.is_watched.store(is_watched, Ordering::Relaxed);
    }
}

/// Takes the pictures of the desktop for one stream.
pub struct Frames {
    pub exchange: Arc<Exchange>,
    pub commands: Sender<Command>,
    pub spare: SharedPicture,
}

impl Frames {
    fn tell(&self, command: Command) {
        // A stream that ended already reported that itself.
        self.commands.send(command).unwrap_or_default();
    }
}

impl FrameSink for Frames {
    fn is_wanted(&self) -> bool {
        self.exchange.is_watched.load(Ordering::Relaxed)
    }

    fn show(&mut self, frame: Frame<'_>) {
        self.spare.size_px = (frame.width_px, frame.height_px);
        self.spare.pixels_rgba.clear();
        self.spare.pixels_rgba.extend_from_slice(frame.pixels_rgba);
        self.exchange.put(&mut self.spare);
        self.tell(Command::Frame);
    }

    fn ended(&mut self) {
        self.tell(Command::Stop);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(number: u8) -> SharedPicture {
        SharedPicture {
            size_px: (1, 1),
            pixels_rgba: vec![number; 4],
        }
    }

    #[test]
    fn only_the_newest_picture_is_sent_and_only_once() {
        let exchange = Exchange::default();
        let mut taken = SharedPicture::default();
        assert!(!exchange.take(&mut taken));
        exchange.put(&mut picture(1));
        exchange.put(&mut picture(2));
        assert!(exchange.take(&mut taken));
        assert_eq!(taken.pixels_rgba, [2; 4]);
        assert!(!exchange.take(&mut taken));
        assert_eq!(taken.pixels_rgba, [2; 4], "the last picture stays");
    }
}
