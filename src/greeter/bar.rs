//! The bar on the login screen, with the state of the computer and the ways to turn it off.

use std::time::{Duration, Instant};

use jiff::ZonedDateTime;
use rmutter::Waker;
use rtk::{Point, Size};
use tracing::error;

use crate::{
    devices::Devices,
    painter::Painter,
    panel::{ClockStyle, Notice, Panel, PanelContent, clock_text},
    scene::Scene,
    session::Ending,
    status::Status,
    system_menu::{self, RowAction, SystemContent, SystemMenu, Ways, slider_level},
    targets::{SubMenu, Target, Targets},
};

/// How long the state of the battery and the network may be out of date.
const STATUS_INTERVAL: Duration = Duration::from_secs(5);

/// What the bar cannot do itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    Suspend,
    Leave(Ending),
    Tell(&'static str),
}

pub struct Bar {
    devices: Option<Devices>,
    status: Status,
    status_read: Instant,
    panel: Panel,
    menu: SystemMenu,
    is_open: bool,
    list: Option<SubMenu>,
}

impl Bar {
    pub fn new() -> Self {
        Self {
            devices: None,
            status: Status::read(),
            status_read: Instant::now(),
            panel: Panel::default(),
            menu: SystemMenu::default(),
            is_open: false,
            list: None,
        }
    }

    pub fn start(&mut self, waker: &Waker) {
        match Devices::start(waker) {
            Ok(devices) => self.devices = Some(devices),
            Err(error) => error!(%error, "The state of the computer cannot be shown"),
        }
    }

    /// Closes the menu and returns whether it was open.
    pub fn close(&mut self) -> bool {
        self.show_list(None, None);
        std::mem::take(&mut self.is_open)
    }

    fn show_list(&mut self, list: Option<SubMenu>, waker: Option<Waker>) {
        self.list = list;
        if let Some(devices) = &mut self.devices {
            devices.follow_networks(waker.filter(|_| list == Some(SubMenu::Wireless)));
        }
    }

    fn refresh(&mut self) {
        if let Some(devices) = &mut self.devices {
            devices.refresh();
        }
        if self.status_read.elapsed() >= STATUS_INTERVAL {
            self.status = Status::read();
            self.status_read = Instant::now();
        }
    }

    fn symbols(&self) -> Vec<String> {
        let speaker = self.devices.as_ref().and_then(|devices| devices.sound.state().speaker);
        let network = self.status.network.symbol().to_owned();
        let speaker = speaker.map(|speaker| speaker.symbol().to_owned());
        let battery = self.status.battery.map(|battery| battery.symbol());
        let power = "system-shutdown-symbolic".to_owned();
        [Some(network), speaker, battery, Some(power)]
            .into_iter()
            .flatten()
            .collect()
    }

    pub fn paint(
        &mut self,
        (screen, clock): (Size, &ZonedDateTime),
        hovered: Option<Target>,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        self.refresh();
        let content = PanelContent {
            look: painter.look,
            width: screen.width,
            clock: clock_text(clock, ClockStyle::default()),
            symbols: self.symbols(),
            charge: None,
            workspace_count: 0,
            active_workspace: 0,
            hovered: hovered.filter(|target| *target == Target::SystemMenu),
            open: self.is_open.then_some(Target::SystemMenu),
            is_transparent: true,
            notice: Notice::None,
            is_shared: false,
            recording: None,
            keyboard: None,
            layout: None,
        };
        let mut panel = Scene::default();
        let places = self.panel.paint(content, painter, &mut panel);
        if self.is_open {
            let devices = self.devices.as_ref();
            let list = self.list;
            let content = SystemContent {
                look: painter.look,
                battery: self.status.battery,
                hovered: hovered.filter(|target| target.is_in_menu()),
                has_buttons: true,
                can_capture: false,
                can_lock: false,
                has_settings: false,
                sliders: devices.map(system_menu::sliders).unwrap_or_default(),
                tiles: system_menu::tiles(devices, None),
                list: list.and_then(|kind| system_menu::list(kind, devices, Ways::Computer, false)),
            };
            self.menu.paint(content, places.system, screen.width, painter, scene);
        }
        scene.append(panel);
    }

    /// Moves a slider to the pointer.
    pub fn drag(&mut self, target: Target, position: Point, targets: &Targets) {
        if let (Target::Slider(kind), Some(devices)) = (target, &mut self.devices)
            && let Some(track) = targets.area(target)
        {
            devices.set_slider(kind, slider_level(track, position.x));
        }
    }

    /// Reacts to a click on the bar or its menu and returns what is left to do.
    pub fn use_target(&mut self, target: Target, waker: Waker) -> Option<Request> {
        match target {
            Target::SystemMenu => {
                let was_open = self.close();
                self.is_open = !was_open;
            }
            Target::SubMenu(list) => self.show_list(Some(list), Some(waker)),
            Target::CloseSubMenu => self.show_list(None, None),
            Target::ListRow(row) => return self.choose(row),
            _ => {
                if let Some(devices) = &mut self.devices {
                    devices.toggle(target);
                }
            }
        }
        None
    }

    fn choose(&mut self, row: usize) -> Option<Request> {
        let action = self.menu.action(row).cloned()?;
        match action {
            RowAction::Suspend => {
                self.close();
                Some(Request::Suspend)
            }
            RowAction::Leave(ending) => {
                self.close();
                Some(Request::Leave(ending))
            }
            RowAction::Network(network) => {
                let devices = self.devices.as_mut()?;
                if devices.switch_network(network) {
                    return None;
                }
                self.close();
                Some(Request::Tell("Log in to use this network for the first time."))
            }
            other => {
                system_menu::use_device(other, self.devices.as_mut()?);
                None
            }
        }
    }
}
