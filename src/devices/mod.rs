//! What the computer can do besides showing windows, such as sound, brightness and radios.

pub mod airplane;
pub mod brightness;
pub mod players;

use rmutter::Waker;
use runome_settings_daemon::client::{
    ServiceLink,
    awake::Awake,
    bluetooth::{Bluetooth, BluetoothRequest},
    network::WirelessNetwork,
    orientation::Orientation,
    power_mode::PowerModes,
    sound::Sound,
    tunnels::{Tunnel, TunnelRequest, Tunnels},
    wifi::{Network, Wifi, WifiRequest},
    wired::{Wired, WiredRequest},
};
use tracing::warn;

use airplane::Airplane;
use brightness::{Brightness, Light};
use players::Players;

use crate::targets::{SliderKind, Target};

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

    /// Switches something on or off, or goes on to its next state.
    pub fn toggle(&mut self, target: Target) {
        match target {
            Target::MuteSpeaker => self.sound.toggle_speaker(),
            Target::Wireless => self.network.request(!self.network.state().is_on),
            Target::Bluetooth => {
                let is_on = self.bluetooth.state().is_on;
                self.bluetooth.request(BluetoothRequest::Power(!is_on));
            }
            Target::PowerMode => {
                if let Some(mode) = self.power_mode.state().next() {
                    self.power_mode.request(mode);
                }
            }
            Target::Wired => {
                let state = self.wired.state();
                let connected = state.devices.iter().find(|device| device.is_connected).cloned();
                let waiting = state.devices.iter().find(|device| device.has_cable).cloned();
                match (connected, waiting) {
                    (Some(device), _) => self.wired.request(WiredRequest::Disconnect(device)),
                    (None, Some(device)) => self.wired.request(WiredRequest::Connect(device)),
                    (None, None) => {}
                }
            }
            Target::Tunnels => {
                let tunnels = self.tunnels.state().clone();
                let running: Vec<Tunnel> = tunnels.iter().filter(|tunnel| tunnel.is_on()).cloned().collect();
                if let Some(first) = tunnels.into_iter().next().filter(|_| running.is_empty()) {
                    self.tunnels.request(TunnelRequest::Switch(first, true));
                }
                for tunnel in running {
                    self.tunnels.request(TunnelRequest::Switch(tunnel, false));
                }
            }
            Target::Airplane => self.airplane.toggle(),
            Target::KeyboardLight => self.keyboard_light.toggle(),
            _ => {}
        }
    }

    pub fn set_slider(&mut self, slider: SliderKind, level: f32) {
        match slider {
            SliderKind::Volume => self.sound.set_volume(level),
            SliderKind::Brightness => self.brightness.set(level),
        }
    }

    /// Searches for networks for as long as somebody looks at them.
    pub fn follow_networks(&mut self, waker: Option<Waker>) {
        let Some(waker) = waker else {
            self.wifi = None;
            return;
        };
        match ServiceLink::start(move || waker.wake()) {
            Ok(mut wifi) => {
                wifi.request(WifiRequest::Search);
                self.wifi = Some(wifi);
            }
            Err(error) => warn!(%error, "The networks cannot be listed"),
        }
    }

    /// Joins or leaves a network, or returns that somebody has to enter its password first.
    pub fn switch_network(&mut self, network: Network) -> bool {
        if network.protection.needs_login() && !network.is_known {
            return false;
        }
        if let Some(wifi) = &mut self.wifi {
            wifi.request(if network.is_connected {
                WifiRequest::Disconnect
            } else {
                WifiRequest::Connect(network, None)
            });
        }
        true
    }
}
