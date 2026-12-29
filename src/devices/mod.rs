//! What the computer can do besides showing windows, such as sound, brightness and radios.

pub mod bluetooth;
pub mod brightness;
pub mod network;
pub mod players;
pub mod power_mode;
pub mod sound;

use rmutter::Waker;

use crate::service_link::ServiceLink;

use bluetooth::Bluetooth;
use brightness::Brightness;
use network::WirelessNetwork;
use players::Players;
use power_mode::PowerModes;
use sound::Sound;

/// Everything the system menu and the media keys change.
pub struct Devices {
    pub sound: Sound,
    pub brightness: Brightness,
    pub players: Players,
    pub network: ServiceLink<WirelessNetwork>,
    pub bluetooth: ServiceLink<Bluetooth>,
    pub power_mode: ServiceLink<PowerModes>,
}

impl Devices {
    pub fn start(waker: &Waker) -> std::io::Result<Self> {
        Ok(Self {
            sound: Sound::start(waker.clone())?,
            brightness: Brightness::start()?,
            players: Players::start()?,
            network: ServiceLink::start(waker.clone())?,
            bluetooth: ServiceLink::start(waker.clone())?,
            power_mode: ServiceLink::start(waker.clone())?,
        })
    }

    /// Takes in what changed since the last time.
    pub fn refresh(&mut self) {
        self.sound.refresh();
        self.network.refresh();
        self.bluetooth.refresh();
        self.power_mode.refresh();
    }
}
