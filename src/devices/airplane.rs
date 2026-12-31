//! Airplane mode, which switches off everything that sends radio waves.

use std::{
    collections::HashMap,
    fs::{File, OpenOptions},
    io::{Read, Write},
    sync::mpsc::{Receiver, Sender, channel},
    thread,
};

use rmutter::Waker;
use tracing::{debug, warn};

const DEVICE_FILE: &str = "/dev/rfkill";
/// Every message of the kernel has at least this many bytes.
const MESSAGE_BYTES: usize = 8;
const ALL_KINDS: u8 = 0;
const OPERATION_REMOVED: u8 = 1;
const OPERATION_CHANGE_ALL: u8 = 3;

/// What the kernel says about one radio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Radio {
    number: u32,
    /// Whether it is off, or nothing when it is gone.
    is_off: Option<bool>,
}

fn read_message(message: [u8; MESSAGE_BYTES]) -> Radio {
    let [a, b, c, d, _, operation, is_off_by_software, is_off_by_switch] = message;
    let is_off = is_off_by_software != 0 || is_off_by_switch != 0;
    Radio {
        number: u32::from_ne_bytes([a, b, c, d]),
        is_off: (operation != OPERATION_REMOVED).then_some(is_off),
    }
}

/// Returns the message that switches all radios.
fn change_message(is_off: bool) -> [u8; MESSAGE_BYTES] {
    [0, 0, 0, 0, ALL_KINDS, OPERATION_CHANGE_ALL, u8::from(is_off), 0]
}

pub struct Airplane {
    changes: Receiver<Radio>,
    radios: HashMap<u32, bool>,
    file: Option<File>,
}

fn follow(mut file: File, sender: &Sender<Radio>, waker: &Waker) {
    // Newer kernels add bytes at the end, which this way are left out.
    let mut message = [0; MESSAGE_BYTES];
    while file.read_exact(&mut message).is_ok() {
        if sender.send(read_message(message)).is_err() {
            return;
        }
        waker.wake();
    }
    debug!("The kernel says no more about the radios");
}

impl Airplane {
    /// Follows the radios, of which there are none when the kernel does not tell.
    pub fn start(waker: &Waker) -> std::io::Result<Self> {
        let (sender, changes) = channel();
        let file = OpenOptions::new().read(true).write(true).open(DEVICE_FILE);
        let file = match file {
            Ok(file) => {
                let (reader, waker) = (file.try_clone()?, waker.clone());
                thread::Builder::new()
                    .name("radios".to_owned())
                    .spawn(move || follow(reader, &sender, &waker))?;
                Some(file)
            }
            Err(error) => {
                debug!(%error, "There is no airplane mode");
                None
            }
        };
        Ok(Self {
            changes,
            radios: HashMap::new(),
            file,
        })
    }

    pub fn refresh(&mut self) {
        for radio in self.changes.try_iter() {
            match radio.is_off {
                Some(is_off) => self.radios.insert(radio.number, is_off),
                None => self.radios.remove(&radio.number),
            };
        }
    }

    /// Returns whether all radios are off, or nothing when there is no radio.
    pub fn is_on(&self) -> Option<bool> {
        (!self.radios.is_empty()).then(|| self.radios.values().all(|is_off| *is_off))
    }

    pub fn toggle(&mut self) {
        let Some((is_on, file)) = self.is_on().zip(self.file.as_mut()) else {
            return;
        };
        if let Err(error) = file.write_all(&change_message(!is_on)) {
            warn!(%error, "Airplane mode could not be changed");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn airplane(messages: &[[u8; MESSAGE_BYTES]]) -> Airplane {
        let (sender, changes) = channel();
        for message in messages {
            sender.send(read_message(*message)).expect("the test still listens");
        }
        let mut airplane = Airplane {
            changes,
            radios: HashMap::new(),
            file: None,
        };
        airplane.refresh();
        airplane
    }

    #[test]
    fn airplane_mode_is_on_when_every_radio_is_off() {
        let [wifi_off, wifi_on] = [1, 0].map(|off| [7, 0, 0, 0, 1, 2, off, 0]);
        let bluetooth_off = [9, 0, 0, 0, 2, 0, 0, 1];
        let bluetooth_gone = [9, 0, 0, 0, 2, OPERATION_REMOVED, 0, 0];
        assert_eq!(airplane(&[]).is_on(), None);
        assert_eq!(airplane(&[wifi_off, bluetooth_off]).is_on(), Some(true));
        assert_eq!(airplane(&[wifi_off, bluetooth_off, wifi_on]).is_on(), Some(false));
        assert_eq!(airplane(&[bluetooth_off, bluetooth_gone]).is_on(), None);
    }
}
