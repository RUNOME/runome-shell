//! What the shortcuts of the desktop do in the shell.

use std::{
    process::{Child, Command},
    time::{Duration, Instant},
};

use rmutter::{Compositor, KeyPress, Keysym, is_built_in};
use rtk::apps::{is_in_path, split_command};
use runome_settings_daemon::{
    layouts,
    screens::{Turn, change_screen, screen_named},
};
use tracing::warn;

use super::{LEVEL_STEP, RunomeShell};
use crate::{
    focus::{self, Way},
    layout::stage,
    level_popup::{LevelContent, PopupDetail},
    menus::Menu,
    screen_use::ScreenUse,
    switcher::{Choice, ItemPicture, SwitcherItem},
    targets::{SettingsPage, SliderKind, Target},
};

/// How soon the second press of Super has to follow to go on to the applications.
pub(super) const DOUBLE_PRESS_TIME: Duration = Duration::from_millis(400);
/// How long a switcher waits for the next press when no modifier is held.
const CHOICE_TIME: Duration = Duration::from_millis(1500);
/// The power button also wakes the computer, which must not send it back to sleep.
const AWAKE_TIME: Duration = Duration::from_secs(5);

const NO_SCREEN_READER: LevelContent = LevelContent {
    symbol: "dialog-information-symbolic",
    detail: PopupDetail::Text("Install Orca to have the screen read aloud"),
};

const NO_PROGRAM: LevelContent = LevelContent {
    symbol: "dialog-warning-symbolic",
    detail: PopupDetail::Text("The program of this shortcut is not installed"),
};

const TILING: LevelContent = LevelContent {
    symbol: "view-dual-symbolic",
    detail: PopupDetail::Text("Windows stand side by side"),
};

const NO_TILING: LevelContent = LevelContent {
    symbol: "focus-windows-symbolic",
    detail: PopupDetail::Text("Windows keep their own places"),
};

const ROTATION_LOCKED: LevelContent = LevelContent {
    symbol: "rotation-locked-symbolic",
    detail: PopupDetail::Text("The screen stays as it is"),
};

const ROTATION_ALLOWED: LevelContent = LevelContent {
    symbol: "rotation-allowed-symbolic",
    detail: PopupDetail::Text("The screen turns with the computer"),
};

/// A part of the desktop that takes the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DesktopPart {
    Windows,
    TopBar,
    Dock,
}

impl DesktopPart {
    const ALL: [Self; 3] = [Self::Windows, Self::TopBar, Self::Dock];

    fn item(self) -> SwitcherItem {
        let (name, symbol) = match self {
            Self::Windows => ("Windows", "focus-windows-symbolic"),
            Self::TopBar => ("Top Bar", "focus-top-bar-symbolic"),
            Self::Dock => ("Dock", "view-app-grid-symbolic"),
        };
        SwitcherItem {
            choice: Choice::Part(self),
            name: name.to_owned(),
            picture: ItemPicture::Symbol(symbol),
        }
    }

    fn has(self, target: Target) -> bool {
        match self {
            Self::Windows => false,
            Self::TopBar => target.is_on_panel(),
            Self::Dock => matches!(target, Target::DashApp(_) | Target::ShowApps),
        }
    }
}

/// What the shell remembers between two shortcuts.
#[derive(Default)]
pub struct ShortcutState {
    super_pressed_at: Option<Instant>,
    /// The part the arrow keys went to last.
    pub key_target: Option<Target>,
    /// The part of the desktop that has the keyboard, other than a window.
    pub part: Option<DesktopPart>,
    /// When a switcher that nobody holds open makes its choice.
    pub choice_at: Option<Instant>,
    slept_at: Option<Instant>,
    screen_reader: Option<Child>,
}

/// Returns the letters that stand for a layout, where an empty one is the layout of the computer.
pub fn layout_letters(code: &str) -> String {
    let own = std::env::var("XKB_DEFAULT_LAYOUT").ok().filter(|name| !name.is_empty());
    let code = if code.is_empty() {
        own.unwrap_or_else(|| "us".to_owned())
    } else {
        code.to_owned()
    };
    let end = code.find(['(', ',']).unwrap_or(code.len());
    code[..end].to_uppercase()
}

pub(super) fn way_of(key: Keysym) -> Option<Way> {
    Some(match key {
        Keysym::Tab => Way::Next,
        Keysym::ISO_Left_Tab => Way::Previous,
        Keysym::Left => Way::Left,
        Keysym::Right => Way::Right,
        Keysym::Up => Way::Up,
        Keysym::Down => Way::Down,
        _ => return None,
    })
}

impl RunomeShell {
    /// Opens or closes the overview, or goes on to the applications when Super was pressed twice.
    pub(super) fn super_pressed(&mut self, now: Instant) {
        let last = self.shortcuts.super_pressed_at.replace(now);
        let is_second = last.is_some_and(|last| now.duration_since(last) <= DOUBLE_PRESS_TIME);
        if is_second && self.overview.is_open() && !self.overview.is_grid_open() {
            self.overview.show(stage::APPS);
        } else {
            self.toggle_overview(stage::WINDOWS);
        }
    }

    pub(super) fn shift_overview(&mut self, is_up: bool) {
        self.menu = None;
        let (is_open, is_grid) = (self.overview.is_open(), self.overview.is_grid_open());
        let stage = match (is_up, is_open, is_grid) {
            (true, false, _) | (false, _, true) => stage::WINDOWS,
            (true, true, _) => stage::APPS,
            (false, ..) => stage::DESKTOP,
        };
        self.overview.show(stage);
    }

    /// Lets the keyboard choose among the messages, starting with the newest one.
    pub(super) fn focus_message(&mut self) {
        if self.menu != Some(Menu::Calendar) {
            self.toggle_menu(Menu::Calendar);
        }
        let newest = self.tray.notifications().first();
        self.go_to(newest.map(|message| Target::Notification(message.id)));
    }

    /// Opens one more window of an application of the dash.
    pub(super) fn open_pinned_again(&mut self, compositor: &mut Compositor, place: usize) {
        let Some(app) = self.dash.pinned(&self.apps).get(place).copied() else {
            return;
        };
        let actions = &self.apps.apps()[app].actions;
        match actions.iter().find(|action| action.id == "new-window") {
            Some(action) => {
                compositor.launch(&action.command());
                self.overview.hide();
            }
            None => self.launch(compositor, app),
        }
    }

    pub(super) fn show_help(&mut self, compositor: &mut Compositor) {
        match self
            .apps
            .position("yelp")
            .or_else(|| self.apps.position("org.gnome.Yelp"))
        {
            Some(app) => self.dash_app_clicked(compositor, app),
            None => self.open_settings_page(compositor, SettingsPage::Keyboard),
        }
    }

    /// Starts the program that reads the screen aloud, or ends it.
    pub(super) fn toggle_screen_reader(&mut self, compositor: &Compositor) {
        if let Some(mut reader) = self.shortcuts.screen_reader.take() {
            let has_ended = matches!(reader.try_wait(), Ok(Some(_)));
            if !has_ended {
                if let Err(error) = reader.kill().and_then(|()| reader.wait()) {
                    warn!(%error, "Could not end the screen reader");
                }
                return;
            }
        }
        let started = Command::new("orca")
            .arg("--replace")
            .envs(compositor.program_variables())
            .spawn();
        match started {
            Ok(reader) => self.shortcuts.screen_reader = Some(reader),
            Err(error) => {
                warn!(%error, "Could not start the screen reader");
                self.level_popup.show(NO_SCREEN_READER, Instant::now());
            }
        }
    }

    /// Runs a command the user gave keys to.
    pub(super) fn run_own_command(&mut self, compositor: &mut Compositor, place: usize) {
        let link = self.settings_link.as_ref();
        let Some(own) = link.and_then(|link| link.settings().own_shortcuts.get(place)) else {
            return;
        };
        let words = split_command(&own.command);
        if words.first().is_some_and(|program| is_in_path(program)) {
            compositor.launch(&words);
        } else {
            warn!(command = own.command, "The program of a shortcut is missing");
            self.level_popup.show(NO_PROGRAM, Instant::now());
        }
    }

    /// Lets windows stand side by side on their own, or stops that.
    pub(super) fn toggle_tiling(&mut self, is_announced: bool) {
        let Some(link) = &mut self.settings_link else {
            return;
        };
        link.change(|settings| settings.tiles_windows = !settings.tiles_windows);
        let content = if link.settings().tiles_windows {
            TILING
        } else {
            NO_TILING
        };
        if is_announced {
            self.level_popup.show(content, Instant::now());
        }
    }

    fn has_rotation_sensor(&self) -> bool {
        let devices = self.devices.as_ref();
        devices.is_some_and(|devices| devices.orientation.state().has_sensor)
    }

    /// Lets the screen turn with the computer, or keeps it as it is now.
    pub(super) fn toggle_rotation_lock(&mut self) {
        if !self.has_rotation_sensor() {
            return;
        }
        let Some(link) = &mut self.settings_link else {
            return;
        };
        link.change(|settings| settings.is_rotation_locked = !settings.is_rotation_locked);
        let is_locked = link.settings().is_rotation_locked;
        let content = if is_locked { ROTATION_LOCKED } else { ROTATION_ALLOWED };
        self.level_popup.show(content, Instant::now());
    }

    /// Turns the picture of a tablet the way it is held, unless the user locked it.
    pub(super) fn follow_orientation(&mut self, compositor: &Compositor) {
        let state = self.devices.as_ref().map(|devices| devices.orientation.state());
        let Some(turn) = state.and_then(|state| state.turn) else {
            return;
        };
        let Some(link) = &mut self.settings_link else {
            return;
        };
        let connected = compositor.connected_screens();
        let Some(name) = connected.iter().find(|name| is_built_in(name)) else {
            return;
        };
        let turn = if compositor.may_be_tablet() { turn } else { Turn::None };
        let settings = link.settings();
        if settings.is_rotation_locked || screen_named(&settings.screens, name).turn == turn {
            return;
        }
        link.change(|settings| change_screen(&mut settings.screens, name, |screen| screen.turn = turn));
    }

    /// Turns the screen of a laptop by a quarter to the right.
    pub(super) fn turn_screen(&mut self, compositor: &Compositor) {
        let connected = compositor.connected_screens();
        let Some(name) = connected.iter().find(|name| is_built_in(name)) else {
            return;
        };
        if let Some(link) = &mut self.settings_link {
            link.change(|settings| {
                change_screen(&mut settings.screens, name, |screen| {
                    screen.turn = match screen.turn {
                        Turn::None => Turn::Right,
                        Turn::Right => Turn::UpsideDown,
                        Turn::UpsideDown => Turn::Left,
                        Turn::Left => Turn::None,
                    }
                });
            });
        }
    }

    pub(super) fn sleep(&mut self) {
        if let Some(session) = &self.session {
            // This clock stands still during sleep, so it counts the time since the computer woke up.
            self.shortcuts.slept_at = Some(Instant::now());
            session.suspend();
        }
    }

    pub(super) fn power_button_pressed(&mut self) {
        let slept_at = self.shortcuts.slept_at;
        if slept_at.is_none_or(|slept_at| slept_at.elapsed() > AWAKE_TIME) {
            self.sleep();
        }
    }

    /// Shows a switcher with one item after the current one selected, or goes on in the open one.
    fn switch(&mut self, items: Vec<SwitcherItem>, current: usize, is_backward: bool, is_held: bool) {
        self.shortcuts.choice_at = (!is_held).then(|| Instant::now() + CHOICE_TIME);
        let is_same_kind = self.switcher.has_kind_of(items.first());
        if is_same_kind {
            self.switcher.step(is_backward);
            return;
        }
        self.menu = None;
        self.switcher.open(items, current, is_backward);
    }

    pub(super) fn switch_windows(&mut self, compositor: &Compositor, is_backward: bool) {
        let items = self.switcher_items(compositor);
        self.switch(items, 0, is_backward, true);
    }

    pub(super) fn switch_screens(&mut self, compositor: &Compositor, is_backward: bool, is_held: bool) {
        let connected = compositor.connected_screens();
        let ways = ScreenUse::choices(connected);
        let Some(settings) = self.settings_link.as_ref().map(|link| link.settings()) else {
            return;
        };
        let current = ScreenUse::current(connected, settings);
        let place = ways.iter().position(|way| *way == current).unwrap_or_default();
        let items = ways.iter().map(|way| SwitcherItem {
            choice: Choice::Screens(*way),
            name: way.name().to_owned(),
            picture: ItemPicture::Symbol(way.symbol()),
        });
        self.switch(items.collect(), place, is_backward, is_held);
    }

    pub(super) fn switch_layout(&mut self, is_backward: bool, is_held: bool) {
        let Some(settings) = self.settings_link.as_ref().map(|link| link.settings()) else {
            return;
        };
        let codes = settings.layouts();
        if codes.len() < 2 {
            return;
        }
        let place = codes.iter().position(|code| *code == settings.keyboard_layout);
        let known = layouts::read();
        let items = codes.into_iter().map(|code| SwitcherItem {
            name: layouts::name_of(&known, &code).to_owned(),
            picture: ItemPicture::Letters(layout_letters(&code)),
            choice: Choice::Layout(code),
        });
        self.switch(items.collect(), place.unwrap_or_default(), is_backward, is_held);
    }

    /// Uses the layout after the current one at once.
    pub(super) fn next_layout(&mut self) {
        if let Some(link) = &mut self.settings_link {
            link.change(|settings| {
                let codes = settings.layouts();
                let place = codes.iter().position(|code| *code == settings.keyboard_layout);
                let next = (place.unwrap_or_default() + 1) % codes.len();
                settings.keyboard_layout.clone_from(&codes[next]);
            });
        }
    }

    pub(super) fn switch_part(&mut self, is_backward: bool) {
        let items = DesktopPart::ALL.map(DesktopPart::item).into();
        let used = self.shortcuts.part.unwrap_or(DesktopPart::Windows);
        let place = DesktopPart::ALL.iter().position(|part| *part == used);
        self.switch(items, place.unwrap_or_default(), is_backward, true);
    }

    /// Closes the open switcher and does what was selected in it.
    pub(super) fn finish_switch(&mut self, compositor: &mut Compositor) {
        self.shortcuts.choice_at = None;
        match self.switcher.finish() {
            None => {}
            Some(Choice::Window(id)) => self.show_window(compositor, id),
            Some(Choice::Screens(way)) => {
                let connected = compositor.connected_screens().to_vec();
                if let Some(link) = &mut self.settings_link {
                    link.change(|settings| way.apply(&connected, settings));
                }
            }
            Some(Choice::Layout(code)) => {
                if let Some(link) = &mut self.settings_link {
                    link.change(|settings| settings.keyboard_layout = code);
                }
            }
            Some(Choice::Part(DesktopPart::Windows)) => self.give_keyboard_back(),
            Some(Choice::Part(part)) => {
                self.overview.hide();
                self.shortcuts.part = Some(part);
                self.go_to(focus::next(&self.targets, None, Way::Next, |target| part.has(target)));
            }
        }
    }

    /// Makes the choice of a switcher that no key holds open.
    pub(super) fn follow_choice(&mut self, compositor: &mut Compositor, now: Instant) {
        if self.shortcuts.choice_at.is_some_and(|time| time <= now) {
            self.finish_switch(compositor);
        }
    }

    pub(super) fn until_choice(&self, now: Instant) -> Option<Duration> {
        let time = self.shortcuts.choice_at?;
        Some(time.saturating_duration_since(now))
    }

    pub(super) fn switcher_key(&mut self, compositor: &mut Compositor, key: Keysym) {
        match key {
            Keysym::Escape => {
                self.shortcuts.choice_at = None;
                self.switcher.finish();
            }
            Keysym::Left | Keysym::Up => self.switcher.step(true),
            Keysym::Right | Keysym::Down => self.switcher.step(false),
            Keysym::Return | Keysym::KP_Enter | Keysym::space => self.finish_switch(compositor),
            _ => {}
        }
    }

    pub(super) fn give_keyboard_back(&mut self) {
        self.shortcuts.part = None;
        self.go_to(None);
    }

    /// Marks a part of the desktop the way the pointer does.
    pub(super) fn go_to(&mut self, target: Option<Target>) {
        self.shortcuts.key_target = target;
        self.hovered = target;
    }

    /// Returns whether the keyboard can go to a part in the current state.
    fn takes_keys(&self, target: Target) -> bool {
        if self.dialog.is_some() {
            matches!(target, Target::DialogCancel | Target::DialogConfirm)
        } else if self.menu.is_some() {
            target.is_in_menu() && !target.is_on_panel() && target != Target::Surface
        } else if self.overview.is_grid_open() {
            matches!(target, Target::App(_) | Target::Folder(_))
        } else {
            self.shortcuts.part.is_some_and(|part| part.has(target))
        }
    }

    /// Goes through menus, dialogs, the panel and the dash, and returns whether the key was used.
    pub(super) fn focus_key(&mut self, compositor: &mut Compositor, press: KeyPress) -> bool {
        let current = self.shortcuts.key_target.filter(|target| self.takes_keys(*target));
        if matches!(press.key, Keysym::Return | Keysym::KP_Enter | Keysym::space) {
            let Some(target) = current else {
                return false;
            };
            self.shortcuts.part = None;
            self.clicked(compositor, target);
            if self.menu.is_none() {
                self.go_to(None);
            }
            return true;
        }
        let Some(way) = way_of(press.key) else {
            return false;
        };
        if let (Some(Target::Slider(kind)), Way::Left | Way::Right) = (current, way) {
            let change = if way == Way::Right { LEVEL_STEP } else { -LEVEL_STEP };
            match kind {
                SliderKind::Volume => self.change_volume(change),
                SliderKind::Brightness => self.change_brightness(change),
            }
            return true;
        }
        let next = focus::next(&self.targets, current, way, |target| self.takes_keys(target));
        if next.is_some() {
            self.go_to(next);
        }
        next.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::Role;

    fn shell() -> RunomeShell {
        let mut shell = RunomeShell::new(None, Vec::new(), Role::default());
        shell.overview.show(stage::DESKTOP);
        shell
    }

    #[test]
    fn super_pressed_twice_opens_the_applications() {
        let mut shell = shell();
        let start = Instant::now();
        shell.super_pressed(start);
        assert!(shell.overview.is_open() && !shell.overview.is_grid_open());
        shell.super_pressed(start + DOUBLE_PRESS_TIME / 2);
        assert!(shell.overview.is_grid_open());
        shell.super_pressed(start + DOUBLE_PRESS_TIME * 4);
        assert!(!shell.overview.is_open());
    }

    #[test]
    fn a_double_click_in_the_corner_opens_the_applications() {
        let mut shell = shell();
        let start = Instant::now();
        shell.click_corner(start);
        assert!(shell.overview.is_open() && !shell.overview.is_grid_open());
        shell.click_corner(start + DOUBLE_PRESS_TIME / 2);
        assert!(shell.overview.is_grid_open());
        shell.click_corner(start + DOUBLE_PRESS_TIME);
        assert!(!shell.overview.is_open(), "a third click starts over");
        shell.click_corner(start + DOUBLE_PRESS_TIME * 4);
        assert!(shell.overview.is_open() && !shell.overview.is_grid_open());
    }

    #[test]
    fn super_pressed_again_later_closes_the_overview() {
        let mut shell = shell();
        let start = Instant::now();
        shell.super_pressed(start);
        shell.super_pressed(start + DOUBLE_PRESS_TIME * 2);
        assert!(!shell.overview.is_open());
    }

    #[test]
    fn the_overview_goes_step_by_step() {
        let mut shell = shell();
        shell.shift_overview(true);
        assert!(shell.overview.is_open() && !shell.overview.is_grid_open());
        shell.shift_overview(true);
        shell.shift_overview(true);
        assert!(shell.overview.is_grid_open());
        shell.shift_overview(false);
        assert!(shell.overview.is_open() && !shell.overview.is_grid_open());
        shell.shift_overview(false);
        shell.shift_overview(false);
        assert!(!shell.overview.is_open());
    }

    #[test]
    fn layouts_have_short_letters() {
        assert_eq!(layout_letters("de"), "DE");
        assert_eq!(layout_letters("us(intl)"), "US");
    }
}
