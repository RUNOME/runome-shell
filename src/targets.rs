//! Parts of the desktop that react to the pointer.

use rmutter::WindowId;
use rtk::{Point, Rect};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SliderKind {
    Volume,
    Brightness,
}

/// A page of the settings that the system menu opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsPage {
    Wireless,
    Bluetooth,
    Appearance,
    Displays,
    Dock,
    Keyboard,
    Network,
    Sound,
    Power,
    DateTime,
}

/// A list that opens inside of the system menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubMenu {
    /// The ways to leave.
    Leave,
    Speaker,
    Wireless,
    Bluetooth,
    Tunnels,
    PowerMode,
}

impl SettingsPage {
    /// Returns the name that the settings program takes on its command line.
    pub fn argument(self) -> &'static str {
        match self {
            SettingsPage::Wireless => "wifi",
            SettingsPage::Bluetooth => "bluetooth",
            SettingsPage::Appearance => "appearance",
            SettingsPage::Displays => "displays",
            SettingsPage::Dock => "dock",
            SettingsPage::Keyboard => "keyboard",
            SettingsPage::Network => "network",
            SettingsPage::Sound => "sound",
            SettingsPage::Power => "power",
            SettingsPage::DateTime => "date-time",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// The workspace dots at the left of the panel.
    Activities,
    Clock,
    SystemMenu,
    /// Free space on the panel or a menu.
    Surface,
    PreviousMonth,
    NextMonth,
    /// The date of today, which leads back to its month.
    Today,
    /// A day of the calendar, counted from the first one in view.
    CalendarDay(i64),
    AddEvent,
    /// The button that removes an event, counted from the top.
    RemoveEvent(usize),
    WorldClocks,
    Weather,
    DarkStyle,
    RotationLock,
    Tiling,
    NightLight,
    MuteSpeaker,
    Slider(SliderKind),
    Wireless,
    Bluetooth,
    PowerMode,
    Wired,
    /// The tile for connections to other networks.
    Tunnels,
    Airplane,
    KeyboardLight,
    ScreenshotButton,
    LockButton,
    SettingsButton,
    /// The charge, which opens the settings for power.
    BatteryButton,
    /// The button that opens a list inside of the system menu.
    SubMenu(SubMenu),
    /// Everything around an open list.
    CloseSubMenu,
    /// A row of the open list, counted from the top.
    ListRow(usize),
    Notification(u32),
    CloseNotification(u32),
    /// The arrow that shows all of a message.
    ExpandNotification(u32),
    /// A button of a message, counted from the left.
    NotificationAction {
        id: u32,
        index: usize,
    },
    ClearNotifications,
    DoNotDisturb,
    DialogCancel,
    DialogConfirm,
    /// A screen or window that can be shared, counted from the first one.
    ShareChoice(usize),
    /// Whether the program may see the same things again without a question.
    ShareMemory,
    /// The sign on the panel that the screen is shared, which ends that.
    StopSharing,
    /// The sign on the panel that a video is recorded, which finishes it.
    StopRecording,
    /// The button on the panel that shows or hides the keyboard on the screen.
    ScreenKeyboard,
    /// The letters of the keyboard layout on the panel, which go on to the next layout.
    KeyboardLayout,
    Search,
    Window(WindowId),
    CloseWindow(WindowId),
    Workspace(usize),
    /// An application in the dash, which goes to its open window first.
    DashApp(usize),
    ShowApps,
    /// An entry of the menu of a right click, counted from the top.
    MenuEntry(usize),
    /// An application in the grid or the search results.
    App(usize),
    GridPage(usize),
    /// Something that an application found, both counted from the top.
    SearchResult {
        answer: usize,
        result: usize,
    },
    /// An application with results, which shows all of them.
    SearchApp(usize),
    /// The button that empties the search entry.
    ClearSearch,
    /// A folder in the grid of applications.
    Folder(usize),
    FolderName,
    FolderPage(usize),
    /// Everything around an open folder.
    CloseFolder,
    /// An account on the login screen, or the place after the last for other names.
    GreeterAccount(usize),
    GreeterBack,
    /// The button that shows or hides the list of desktops.
    GreeterDesktops,
    GreeterDesktop(usize),
    /// The button on the login screen that makes it easier to use.
    GreeterAssistance,
    LargeText,
    /// The button that shows the secret that is typed.
    RevealAnswer,
    SubmitAnswer,
    /// The button on the lock screen that lets somebody else log in.
    SwitchUser,
}

impl Target {
    /// Returns whether the part is a button on the panel.
    pub fn is_on_panel(self) -> bool {
        matches!(
            self,
            Target::Activities
                | Target::Clock
                | Target::SystemMenu
                | Target::StopSharing
                | Target::StopRecording
                | Target::ScreenKeyboard
                | Target::KeyboardLayout
        )
    }

    /// Returns whether the part is something that a search found.
    pub fn is_found(self) -> bool {
        matches!(
            self,
            Target::App(_) | Target::SearchResult { .. } | Target::SearchApp(_)
        )
    }

    /// Returns the message that the part belongs to.
    pub fn notification(self) -> Option<u32> {
        match self {
            Target::Notification(id)
            | Target::CloseNotification(id)
            | Target::ExpandNotification(id)
            | Target::NotificationAction { id, .. } => Some(id),
            _ => None,
        }
    }

    /// Returns whether the part belongs to a menu, which stays open when it is clicked.
    pub fn is_in_menu(self) -> bool {
        matches!(
            self,
            Target::Surface
                | Target::PreviousMonth
                | Target::NextMonth
                | Target::Today
                | Target::CalendarDay(_)
                | Target::AddEvent
                | Target::RemoveEvent(_)
                | Target::WorldClocks
                | Target::Weather
                | Target::DarkStyle
                | Target::RotationLock
                | Target::Tiling
                | Target::NightLight
                | Target::MuteSpeaker
                | Target::Slider(_)
                | Target::Wireless
                | Target::Bluetooth
                | Target::PowerMode
                | Target::Wired
                | Target::Tunnels
                | Target::Airplane
                | Target::KeyboardLight
                | Target::ScreenshotButton
                | Target::BatteryButton
                | Target::SubMenu(_)
                | Target::CloseSubMenu
                | Target::ListRow(_)
                | Target::LockButton
                | Target::SettingsButton
                | Target::Clock
                | Target::SystemMenu
                | Target::Notification(_)
                | Target::CloseNotification(_)
                | Target::ExpandNotification(_)
                | Target::NotificationAction { .. }
                | Target::ClearNotifications
                | Target::DoNotDisturb
                | Target::LargeText
        )
    }
}

/// Remembers where the parts were drawn last, front to back.
#[derive(Default)]
pub struct Targets {
    areas: Vec<(Rect, Target)>,
}

impl Targets {
    /// Moves every part.
    pub fn moved(mut self, by: Point) -> Self {
        for (rect, _) in &mut self.areas {
            *rect = rect.translated(by.x, by.y);
        }
        self
    }

    /// Puts other parts behind the ones here.
    pub fn append(&mut self, mut other: Targets) {
        self.areas.append(&mut other.areas);
    }

    /// Adds a part behind the ones added before.
    pub fn add(&mut self, rect: Rect, target: Target) {
        self.areas.push((rect, target));
    }

    /// Returns every part, front to back.
    pub fn all(&self) -> &[(Rect, Target)] {
        &self.areas
    }

    /// Returns where a part is, if it is on the screen.
    pub fn area(&self, target: Target) -> Option<Rect> {
        self.areas
            .iter()
            .find(|(_, other)| *other == target)
            .map(|(rect, _)| *rect)
    }

    pub fn at(&self, position: Point) -> Option<Target> {
        self.areas
            .iter()
            .find(|(rect, _)| rect.contains(position))
            .map(|(_, target)| *target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_front_part_wins() {
        let mut targets = Targets::default();
        targets.add(Rect::new(10.0, 10.0, 10.0, 10.0), Target::Clock);
        targets.add(Rect::new(0.0, 0.0, 100.0, 100.0), Target::Surface);
        assert_eq!(targets.at(Point::new(15.0, 15.0)), Some(Target::Clock));
        assert_eq!(targets.at(Point::new(50.0, 50.0)), Some(Target::Surface));
        assert_eq!(targets.at(Point::new(200.0, 0.0)), None);
    }
}
