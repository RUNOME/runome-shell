//! What the computer can do besides showing windows, such as sound, brightness and radios.

pub mod airplane;
pub mod brightness;
pub mod players;

use rmutter::Waker;
use runome_settings_daemon::client::{
    ServiceLink, awake::Awake, bluetooth::Bluetooth, network::WirelessNetwork, orientation::Orientation,
    power_mode::PowerModes, sound::Sound, tunnels::Tunnels, wifi::Wifi, wired::Wired,
};

use airplane::Airplane;
use brightness::{Brightness, Light};
use players::Players;

/// Everything the system menu and the media keys change.
pub struct Devices {
    pub sound: Sound,
    pub brightness: Brightness,
    pub keyboard_light: Brightness,
    pub players: Players,
    pub network: ServiceLink<WirelessNetwork>,
    /// The networks around the computer, followed only while the user looks at them.
    pub wifi: Option<ServiceLink<Wifi>>,
    pub wired: ServiceLink<Wired>,
    pub tunnels: ServiceLink<Tunnels>,
    pub airplane: Airplane,
    pub bluetooth: ServiceLink<Bluetooth>,
    pub power_mode: ServiceLink<PowerModes>,
    pub awake: ServiceLink<Awake>,
    pub orientation: ServiceLink<Orientation>,
}

impl Devices {
    pub fn start(waker: &Waker) -> std::io::Result<Self> {
        let wake = || {
            let waker = waker.clone();
            move || waker.wake()
        };
        Ok(Self {
            sound: Sound::start(wake())?,
            brightness: Brightness::start(Light::Screen)?,
            keyboard_light: Brightness::start(Light::Keyboard)?,
            players: Players::start()?,
            network: ServiceLink::start(wake())?,
            wifi: None,
            wired: ServiceLink::start(wake())?,
            tunnels: ServiceLink::start(wake())?,
            airplane: Airplane::start(waker)?,
            bluetooth: ServiceLink::start(wake())?,
            power_mode: ServiceLink::start(wake())?,
            awake: ServiceLink::start(wake())?,
            orientation: ServiceLink::start(wake())?,
        })
    }

    /// Takes in what changed since the last time.
    pub fn refresh(&mut self) {
        self.sound.refresh();
        self.network.refresh();
        if let Some(wifi) = &mut self.wifi {
            wifi.refresh();
        }
        self.wired.refresh();
        self.tunnels.refresh();
        self.airplane.refresh();
        self.bluetooth.refresh();
        self.power_mode.refresh();
        self.awake.refresh();
        self.orientation.refresh();
    }
}
