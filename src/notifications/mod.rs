//! Messages that programs show to the user.

mod cards;
mod server;
mod text;
mod tray;

use std::sync::Arc;

use jiff::Timestamp;
use rtk::Pixmap;

pub use cards::{Cards, ListView};
pub use server::{NotificationEvent, NotificationServer};
pub use text::limited;
pub use tray::{Surroundings, Tray};

/// What a click on the message itself does, by the rules of the notification service.
pub const DEFAULT_ACTION: &str = "default";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Urgency {
    Low,
    #[default]
    Normal,
    /// Stays until the user reacts.
    Critical,
}

/// Something the user can do about a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Action {
    /// The name the program knows it by.
    pub key: String,
    pub label: String,
}

#[derive(Clone, Debug)]
pub struct Notification {
    pub id: u32,
    pub app_name: String,
    /// The program's name in the list of installed applications, if it told it.
    pub app_id: Option<String>,
    pub icon: String,
    pub image: Option<Arc<Pixmap>>,
    pub title: String,
    pub body: String,
    pub actions: Vec<Action>,
    pub urgency: Urgency,
    /// Whether the message is worthless once it left the screen.
    pub is_transient: bool,
    /// Whether the message stays after the user reacted to it.
    pub is_resident: bool,
    pub arrived: Timestamp,
}

impl Notification {
    pub fn has_default_action(&self) -> bool {
        self.actions.iter().any(|action| action.key == DEFAULT_ACTION)
    }

    /// Returns the actions that get a button.
    pub fn buttons(&self) -> impl Iterator<Item = &Action> {
        const MAX_BUTTONS: usize = 3;
        self.actions
            .iter()
            .filter(|action| action.key != DEFAULT_ACTION)
            .take(MAX_BUTTONS)
    }
}

/// Why a message is gone, with the numbers programs expect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum CloseReason {
    Expired = 1,
    Dismissed = 2,
    ClosedByProgram = 3,
}
