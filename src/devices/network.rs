//! Wireless networks, as managed by NetworkManager.

use zbus::{Connection, OwnedObjectPath};

use crate::service_link::{Bus, Service};

#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager",
    default_service = "org.freedesktop.NetworkManager",
    default_path = "/org/freedesktop/NetworkManager"
)]
trait NetworkManager {
    #[zbus(property(emits_changed_signal = "false"))]
    fn wireless_enabled(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn set_wireless_enabled(&self, is_on: bool) -> zbus::Result<()>;
    #[zbus(property(emits_changed_signal = "false"))]
    fn wireless_hardware_enabled(&self) -> zbus::Result<bool>;
    #[zbus(property(emits_changed_signal = "false"))]
    fn active_connections(&self) -> zbus::Result<Vec<OwnedObjectPath>>;
    fn get_devices(&self) -> zbus::Result<Vec<OwnedObjectPath>>;
}

#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager.Connection.Active",
    default_service = "org.freedesktop.NetworkManager"
)]
trait ActiveConnection {
    #[zbus(property(emits_changed_signal = "false"))]
    fn id(&self) -> zbus::Result<String>;
    #[zbus(property(emits_changed_signal = "false"), name = "Type")]
    fn kind(&self) -> zbus::Result<String>;
}

#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager.Device",
    default_service = "org.freedesktop.NetworkManager"
)]
trait Device {
    #[zbus(property(emits_changed_signal = "false"))]
    fn device_type(&self) -> zbus::Result<u32>;
}

const WIRELESS_DEVICE: u32 = 2;
const WIRELESS_CONNECTION: &str = "802-11-wireless";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WirelessState {
    pub has_card: bool,
    pub is_on: bool,
    /// The network in use.
    pub name: Option<String>,
}

pub struct WirelessNetwork;

async fn has_wireless_card(bus: &Connection, manager: &NetworkManagerProxy<'_>) -> zbus::Result<bool> {
    for path in manager.get_devices().await? {
        let device = DeviceProxy::builder(bus).path(path).build().await?;
        if device.device_type().await? == WIRELESS_DEVICE {
            return Ok(true);
        }
    }
    Ok(false)
}

async fn network_name(bus: &Connection, manager: &NetworkManagerProxy<'_>) -> zbus::Result<Option<String>> {
    for path in manager.active_connections().await? {
        let connection = ActiveConnectionProxy::builder(bus).path(path).build().await?;
        if connection.kind().await? == WIRELESS_CONNECTION {
            return connection.id().await.map(Some);
        }
    }
    Ok(None)
}

impl Service for WirelessNetwork {
    const BUS: Bus = Bus::Computer;
    const BUS_NAME: &'static str = "org.freedesktop.NetworkManager";
    const WATCHED_PATH: Option<&'static str> = Some("/org/freedesktop/NetworkManager");
    type State = WirelessState;
    /// Whether the radio is on.
    type Request = bool;

    async fn read(bus: &Connection) -> zbus::Result<WirelessState> {
        let manager = NetworkManagerProxy::new(bus).await?;
        let is_allowed = manager.wireless_hardware_enabled().await?;
        Ok(WirelessState {
            has_card: has_wireless_card(bus, &manager).await?,
            is_on: is_allowed && manager.wireless_enabled().await?,
            name: network_name(bus, &manager).await?,
        })
    }

    async fn apply(bus: &Connection, is_on: &bool) -> zbus::Result<()> {
        NetworkManagerProxy::new(bus).await?.set_wireless_enabled(*is_on).await
    }
}
