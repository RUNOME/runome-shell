//! Bluetooth, as managed by BlueZ.

use std::collections::HashMap;

use zbus::{Connection, OwnedVariant, fdo::ObjectManagerProxy};

use crate::service_link::{Bus, Service};

const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";

#[zbus::proxy(interface = "org.bluez.Adapter1", default_service = "org.bluez")]
trait Adapter {
    #[zbus(property)]
    fn set_powered(&self, is_on: bool) -> zbus::Result<()>;
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BluetoothState {
    /// The adapter in use, if there is one.
    pub adapter: Option<String>,
    pub is_on: bool,
    /// Names of the connected devices.
    pub connected: Vec<String>,
}

pub struct Bluetooth;

type Properties = HashMap<String, OwnedVariant>;

fn is_set(properties: &Properties, name: &str) -> bool {
    properties
        .get(name)
        .is_some_and(|value| value.downcast_ref::<bool>().unwrap_or(false))
}

impl Service for Bluetooth {
    const BUS: Bus = Bus::Computer;
    const BUS_NAME: &'static str = "org.bluez";
    const WATCHED_PATH: Option<&'static str> = None;
    type State = BluetoothState;
    /// Whether the radio is on.
    type Request = bool;

    async fn read(bus: &Connection) -> zbus::Result<BluetoothState> {
        let manager = ObjectManagerProxy::builder(bus)
            .destination(Self::BUS_NAME)
            .path("/")
            .build()
            .await?;
        let mut state = BluetoothState::default();
        let mut objects: Vec<_> = manager.get_managed_objects().await?.into_iter().collect();
        objects.sort_by(|(first, _), (second, _)| first.as_str().cmp(second.as_str()));
        for (path, interfaces) in objects {
            for (name, properties) in &interfaces {
                if name.as_str() == ADAPTER && state.adapter.is_none() {
                    state.adapter = Some(path.to_string());
                    state.is_on = is_set(properties, "Powered");
                } else if name.as_str() == DEVICE && is_set(properties, "Connected") {
                    let alias = properties.get("Alias");
                    state
                        .connected
                        .extend(alias.and_then(|alias| alias.downcast_ref::<String>().ok()));
                }
            }
        }
        Ok(state)
    }

    async fn apply(bus: &Connection, is_on: &bool) -> zbus::Result<()> {
        let Some(adapter) = Self::read(bus).await?.adapter else {
            return Ok(());
        };
        let adapter = AdapterProxy::builder(bus).path(adapter).build().await?;
        adapter.set_powered(*is_on).await
    }
}
