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
/// Shows the file that a message is about in its folder.
pub const SHOW_IN_FILES: &str = "show-in-files";

/// The numbers of the messages of the desktop itself, which programs never reach because theirs count up from one.
pub const SCREENSHOT_ID: u32 = u32::MAX;
pub const RECORDING_ID: u32 = SCREENSHOT_ID - 1;
pub const EYE_BREAK_ID: u32 = RECORDING_ID - 1;
pub const MOVE_BREAK_ID: u32 = RECORDING_ID - 2;
pub const SCREEN_LIMIT_ID: u32 = RECORDING_ID - 3;
/// The first of the messages about programs without a window, which count down.
pub const FIRST_BACKGROUND_ID: u32 = RECORDING_ID - 4;

/// Returns what the user can do with a file that was just saved.
pub fn file_actions() -> Vec<Action> {
    let action = |key: &str, label: &str| Action {
        key: key.to_owned(),
        label: label.to_owned(),
    };
    vec![action(DEFAULT_ACTION, ""), action(SHOW_IN_FILES, "Show in Files")]
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_file_gets_one_button() {
        let message = Notification {
            id: SCREENSHOT_ID,
            app_name: String::new(),
            app_id: None,
            icon: String::new(),
            image: None,
            title: String::new(),
            body: String::new(),
            actions: file_actions(),
            urgency: Urgency::Normal,
            is_transient: false,
            is_resident: false,
            arrived: Timestamp::now(),
        };
        assert!(message.has_default_action());
        let keys: Vec<_> = message.buttons().map(|action| action.key.as_str()).collect();
        assert_eq!(keys, [SHOW_IN_FILES]);
    }
}
