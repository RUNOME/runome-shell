//! The login screen, which shows the accounts of the computer and asks for the password.

mod bar;
mod conversation;
mod link;
mod picture;

use std::{path::PathBuf, time::Duration};

use jiff::ZonedDateTime;
use rdm::messages::{Account, FromGreeter, PowerAction, ToGreeter};
use rmutter::{
    Actor, Compositor, Finger, Insets, KeyPress, Keysym, MouseButton, Preferences, Shell, ShellAction, Texture,
    TitleBar,
};
use rtk::{Color, Point, Rect, Size};
use tracing::error;

use crate::{
    background,
    end_dialog::{EndDialog, EndDialogPicture},
    greeter::{
        bar::{Bar, Request},
        conversation::{Conversation, Stage},
        link::ManagerLink,
        picture::{Pictures, place_over_assistance},
    },
    painter::Painter,
    portraits::Portraits,
    scene::Scene,
    screen_keyboard::{self, Need, Presser, ScreenKeyboard},
    session::Ending,
    system_menu::{SystemContent, SystemMenu, assistance_tiles},
    targets::{Target, Targets},
    title_bars::TitleBars,
    until_next_minute,
};

/// What makes the login screen easier to use.
#[derive(Default)]
struct Assistance {
    is_open: bool,
    has_keyboard: bool,
    /// The size of everything before it was enlarged.
    usual_scale: Option<f32>,
    menu: SystemMenu,
}

/// Lets a second end before the text about it changes.
const SHORT_DELAY: Duration = Duration::from_millis(5);

pub struct Greeter {
    socket: PathBuf,
    link: Option<ManagerLink>,
    conversation: Conversation,
    is_desktop_list_open: bool,
    bar: Bar,
    assistance: Assistance,
    /// The question before the computer turns off.
    dialog: Option<EndDialog>,
    dialog_picture: EndDialogPicture,
    backdrop: Texture,
    shade: Texture,
    painter: Painter,
    keyboard: ScreenKeyboard,
    portraits: Portraits,
    pictures: Pictures,
    title_bars: TitleBars,
    targets: Targets,
    hovered: Option<Target>,
    pressed: Option<Target>,
}

/// Lists the accounts that have a picture, with its file.
fn picture_files(accounts: &[Account]) -> Vec<(String, PathBuf)> {
    let file = |account: &Account| Some((account.name.clone(), account.picture.clone()?));
    accounts.iter().filter_map(file).collect()
}

impl Greeter {
    /// Prepares a login screen that talks to the login manager at a socket.
    pub fn new(socket: PathBuf) -> Self {
        let painter = Painter::new();
        Self {
            socket,
            link: None,
            conversation: Conversation::new(),
            is_desktop_list_open: false,
            bar: Bar::new(),
            assistance: Assistance::default(),
            dialog: None,
            dialog_picture: EndDialogPicture::default(),
            backdrop: background::plain(painter.dark_palette().window),
            shade: background::plain(Color::BLACK),
            painter,
            keyboard: ScreenKeyboard::default(),
            portraits: Portraits::default(),
            pictures: Pictures::new(),
            title_bars: TitleBars::default(),
            targets: Targets::default(),
            hovered: None,
            pressed: None,
        }
    }

    fn send(&mut self, message: Option<FromGreeter>) {
        if let Some((link, message)) = self.link.as_mut().zip(message) {
            link.send(&message);
        }
    }

    /// Reacts to everything the login manager said.
    fn follow_manager(&mut self, compositor: &Compositor) {
        while let Some(message) = self.link.as_ref().and_then(ManagerLink::message) {
            let Some(message) = message else {
                // The manager starts a new login screen when it is back.
                self.link = None;
                compositor.quit();
                return;
            };
            if let ToGreeter::Choices { accounts, .. } = &message {
                self.portraits = Portraits::load(picture_files(accounts), compositor.waker());
            }
            let answer = self.conversation.told(message);
            self.send(answer);
        }
        if self.conversation.stage == Stage::Done {
            compositor.quit();
        }
    }

    /// Logs somebody in when nobody used the computer for long enough, and returns what to say before that.
    fn follow_timed_login(&mut self, compositor: &mut Compositor) -> Option<String> {
        let timed_login = self.conversation.timed_login.clone()?;
        let idle = compositor.idle_time();
        let wait = Duration::from_secs(timed_login.seconds.into());
        let left = wait.saturating_sub(idle);
        let seconds_left = left.as_secs_f32().ceil();
        if left.is_zero() {
            self.conversation.timed_login = None;
            self.send(Some(FromGreeter::TimeIsUp));
        } else {
            // The text changes with every second.
            compositor.redraw_after(left - Duration::from_secs_f32(seconds_left - 1.0).min(left) + SHORT_DELAY);
        }
        let mut accounts = self.conversation.accounts.iter();
        let known = accounts.find(|account| account.name == timed_login.account);
        let name = known.map_or(&timed_login.account, |account| &account.full_name);
        Some(format!("{name} is logged in after {seconds_left} seconds."))
    }

    /// Closes every menu and returns whether one was open.
    fn close_menus(&mut self) -> bool {
        let was_list_open = std::mem::take(&mut self.is_desktop_list_open);
        let was_assistance_open = std::mem::take(&mut self.assistance.is_open);
        self.bar.close() || was_list_open || was_assistance_open
    }

    fn use_target(&mut self, compositor: &mut Compositor, target: Target) {
        let was_list_open = self.is_desktop_list_open;
        let was_assistance_open = self.assistance.is_open;
        if !target.is_in_menu() && target != Target::ScreenKeyboard {
            self.close_menus();
        }
        let message = match target {
            Target::GreeterAccount(place) => self.conversation.choose(place),
            Target::GreeterBack => self.conversation.cancel(),
            Target::SubmitAnswer => self.conversation.submit(),
            Target::RevealAnswer => {
                self.conversation.toggle_reveal();
                None
            }
            Target::GreeterDesktops => {
                self.is_desktop_list_open = !was_list_open;
                None
            }
            Target::GreeterDesktop(place) => self.conversation.use_desktop(place),
            Target::GreeterAssistance => {
                self.assistance.is_open = !was_assistance_open;
                None
            }
            Target::ScreenKeyboard => {
                self.assistance.has_keyboard = !self.assistance.has_keyboard;
                None
            }
            Target::LargeText => {
                self.toggle_large_text(compositor);
                None
            }
            Target::DialogCancel => {
                self.dialog = None;
                None
            }
            Target::DialogConfirm => self.leave(),
            other => self.use_bar(compositor, other),
        };
        self.send(message);
    }

    fn use_bar(&mut self, compositor: &Compositor, target: Target) -> Option<FromGreeter> {
        match self.bar.use_target(target, compositor.waker())? {
            Request::Suspend => Some(FromGreeter::Power(PowerAction::Suspend)),
            Request::Leave(ending) => {
                let has_sessions = self.conversation.accounts.iter().any(|account| account.is_logged_in);
                self.dialog = Some(EndDialog::at_login(ending, has_sessions));
                None
            }
            Request::Tell(text) => {
                text.clone_into(&mut self.conversation.message);
                None
            }
        }
    }

    /// Turns the computer off after the user said yes.
    fn leave(&mut self) -> Option<FromGreeter> {
        let (ending, _) = self.dialog.take()?.confirm()?;
        let action = match ending {
            Ending::Restart => PowerAction::Restart,
            Ending::PowerOff => PowerAction::PowerOff,
            Ending::LogOut => return None,
        };
        Some(FromGreeter::Power(action))
    }

    fn toggle_large_text(&mut self, compositor: &mut Compositor) {
        const ENLARGEMENT: f32 = 1.25;
        let scale = match self.assistance.usual_scale.take() {
            Some(_) => None,
            None => {
                let usual = self.painter.look.scale;
                self.assistance.usual_scale = Some(usual);
                Some(f64::from(usual * ENLARGEMENT))
            }
        };
        let preferences = compositor.preferences().clone();
        compositor.set_preferences(Preferences { scale, ..preferences });
    }

    fn paint_assistance(&mut self, screen: Size, scene: &mut Scene) {
        let assistance = &mut self.assistance;
        let content = SystemContent {
            look: self.painter.look,
            battery: None,
            hovered: self.hovered,
            has_buttons: false,
            can_capture: false,
            can_lock: false,
            has_settings: false,
            sliders: Vec::new(),
            tiles: assistance_tiles(assistance.usual_scale.is_some(), assistance.has_keyboard),
            list: None,
        };
        let place = |size| place_over_assistance(screen, size);
        assistance.menu.paint_at(content, place, &mut self.painter, scene);
    }
}

impl Shell for Greeter {
    /// No program runs before the login.
    fn allows_x11(&self) -> bool {
        false
    }

    fn started(&mut self, compositor: &mut Compositor) {
        self.bar.start(&compositor.waker());
        match ManagerLink::connect(&self.socket, compositor.waker()) {
            Ok(link) => self.link = Some(link),
            Err(error) => {
                error!(%error, socket = %self.socket.display(), "The login manager does not answer");
                compositor.quit();
            }
        }
    }

    fn insets(&self) -> Insets {
        Insets::default()
    }

    fn paint(&mut self, compositor: &mut Compositor, screen: Size, scale: f32) -> Vec<Actor> {
        self.follow_manager(compositor);
        self.portraits.refresh();
        let timed_login = self.follow_timed_login(compositor);
        self.painter.look.scale = scale;
        let clock = ZonedDateTime::now();
        compositor.redraw_after(until_next_minute(&clock));
        let mut scene = Scene::default();
        let need = Need {
            is_offered: self.assistance.has_keyboard || compositor.is_touched(),
            is_typing: self.conversation.is_asking(),
        };
        let strokes = self.keyboard.follow(screen, need);
        screen_keyboard::send(compositor, strokes);
        let layout = &compositor.preferences().keyboard_layout;
        self.keyboard.paint(layout, &mut self.painter, &mut scene);
        if let Some(dialog) = &self.dialog {
            let painter = &mut self.painter;
            self.dialog_picture
                .paint(dialog, screen, self.hovered, &self.shade, painter, &mut scene);
        }
        if self.assistance.is_open {
            self.paint_assistance(screen, &mut scene);
        }
        self.bar
            .paint((screen, &clock), self.hovered, &mut self.painter, &mut scene);
        self.pictures.paint(
            &self.conversation,
            &picture::Around {
                screen,
                room: self.keyboard.room(),
                hovered: self.hovered,
                portraits: &self.portraits,
                is_desktop_list_open: self.is_desktop_list_open,
                is_caps_lock_on: compositor.is_caps_lock_on(),
                timed_login,
            },
            &mut self.painter,
            &mut scene,
        );
        scene.picture(&self.backdrop, Rect::from_size(screen), 1.0);
        self.targets = scene.targets;
        scene.actors
    }

    fn title_bar(&mut self, title_bar: TitleBar, scale: f32) -> Texture {
        self.painter.look.scale = scale;
        self.title_bars.picture(title_bar, &mut self.painter)
    }

    fn is_animating(&self) -> bool {
        false
    }

    fn has_keyboard(&self) -> bool {
        true
    }

    fn pointer_moved(&mut self, _compositor: &mut Compositor, position: Point) -> bool {
        self.hovered = self.targets.at(position);
        if let Some(target) = self.pressed {
            self.bar.drag(target, position, &self.targets);
        }
        true
    }

    fn button(&mut self, compositor: &mut Compositor, position: Point, button: MouseButton, is_pressed: bool) -> bool {
        if button != MouseButton::Left {
            return true;
        }
        let strokes = if is_pressed {
            self.keyboard.press(Presser::Pointer, position)
        } else {
            Some(self.keyboard.release(Presser::Pointer))
        };
        let is_typed = is_pressed && strokes.is_some();
        screen_keyboard::send(compositor, strokes.unwrap_or_default());
        if is_typed {
            return true;
        }
        let target = self.targets.at(position);
        if is_pressed {
            if self.conversation.is_asking() {
                self.keyboard.invite();
            }
            self.pressed = target;
            if let Some(target) = target {
                self.bar.drag(target, position, &self.targets);
            }
        } else if let Some(target) = self.pressed.take().filter(|pressed| Some(*pressed) == target) {
            self.use_target(compositor, target);
        } else if target.is_none() {
            self.close_menus();
        }
        true
    }

    fn finger_down(&mut self, compositor: &mut Compositor, finger: Finger, position: Point) -> bool {
        let strokes = self.keyboard.press(Presser::Finger(finger), position);
        let is_typed = strokes.is_some();
        screen_keyboard::send(compositor, strokes.unwrap_or_default());
        is_typed
    }

    fn finger_up(&mut self, compositor: &mut Compositor, finger: Finger) {
        let strokes = self.keyboard.release(Presser::Finger(finger));
        screen_keyboard::send(compositor, strokes);
    }

    fn scrolled(&mut self, _compositor: &mut Compositor, _position: Point, _notches: f64) -> bool {
        true
    }

    fn key(&mut self, _compositor: &mut Compositor, press: KeyPress) {
        let is_escape = press.key == Keysym::Escape;
        if self.dialog.is_some() {
            let message = match press.key {
                Keysym::Return | Keysym::KP_Enter => self.leave(),
                _ => None,
            };
            if is_escape {
                self.dialog = None;
            }
            self.send(message);
            return;
        }
        // Escape closes only what was opened last.
        if self.close_menus() && is_escape {
            return;
        }
        let message = self.conversation.key(press);
        self.send(message);
    }

    /// Ignores shortcuts, since nothing can be started before somebody logs in.
    fn action(&mut self, _compositor: &mut Compositor, _action: ShellAction) {}
}
