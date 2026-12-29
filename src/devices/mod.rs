//! What the computer can do besides showing windows, such as sound, brightness and radios.

pub mod bluetooth;
pub mod brightness;
pub mod network;
pub mod players;
pub mod power_mode;
pub mod sound;
mod system_link;

use rmutter::Waker;

use bluetooth::Bluetooth;
use brightness::Brightness;
use network::WirelessNetwork;
use players::Players;
use power_mode::PowerModes;
use sound::Sound;
use system_link::SystemLink;

/// Everything the system menu and the media keys change.
pub struct Devices {
    pub sound: Sound,
    pub brightness: Brightness,
    pub players: Players,
    pub network: SystemLink<WirelessNetwork>,
    pub bluetooth: SystemLink<Bluetooth>,
    pub power_mode: SystemLink<PowerModes>,
}

impl Devices {
    pub fn start(waker: &Waker) -> std::io::Result<Self> {
        Ok(Self {
            sound: Sound::start(waker.clone())?,
            brightness: Brightness::start()?,
            players: Players::start()?,
            network: SystemLink::start(waker.clone())?,
            bluetooth: SystemLink::start(waker.clone())?,
            power_mode: SystemLink::start(waker.clone())?,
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
