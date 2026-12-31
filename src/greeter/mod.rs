//! The login screen, which shows the accounts of the computer and asks for the password.

mod conversation;
mod link;
mod picture;

use std::path::PathBuf;

use jiff::ZonedDateTime;
use rdm::messages::{FromGreeter, PowerAction};
use rmutter::{Actor, Compositor, Finger, Insets, KeyPress, MouseButton, Shell, ShellAction, Texture, TitleBar};
use rtk::{Point, Rect, Size};
use tracing::error;

use crate::{
    background::{Background, Chosen},
    greeter::{
        conversation::{Conversation, Stage},
        link::ManagerLink,
        picture::Pictures,
    },
    painter::Painter,
    scene::Scene,
    screen_keyboard::{self, Need, Presser, ScreenKeyboard},
    targets::{Target, Targets},
    title_bars::TitleBars,
    until_next_minute,
};

pub struct Greeter {
    socket: PathBuf,
    link: Option<ManagerLink>,
    conversation: Conversation,
    is_desktop_list_open: bool,
    background: Background,
    painter: Painter,
    keyboard: ScreenKeyboard,
    pictures: Pictures,
    title_bars: TitleBars,
    targets: Targets,
    hovered: Option<Target>,
    pressed: Option<Target>,
}

impl Greeter {
    /// Prepares a login screen that talks to the login manager at a socket.
    pub fn new(socket: PathBuf) -> Self {
        Self {
            socket,
            link: None,
            conversation: Conversation::new(),
            is_desktop_list_open: false,
            background: Background::new(Chosen::Plain),
            painter: Painter::new(),
            keyboard: ScreenKeyboard::default(),
            pictures: Pictures::default(),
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
            let answer = self.conversation.told(message);
            self.send(answer);
        }
        if self.conversation.stage == Stage::Done {
            compositor.quit();
        }
    }

    fn use_target(&mut self, target: Target) {
        let was_open = std::mem::take(&mut self.is_desktop_list_open);
        let message = match target {
            Target::GreeterAccount(place) => self.conversation.choose(place),
            Target::GreeterBack => self.conversation.cancel(),
            Target::GreeterDesktops => {
                self.is_desktop_list_open = !was_open;
                None
            }
            Target::GreeterDesktop(place) => self.conversation.use_desktop(place),
            Target::GreeterPower(action) => Some(FromGreeter::Power(action)),
            _ => None,
        };
        self.send(message);
    }
}

impl Shell for Greeter {
    /// No program runs before the login.
    fn allows_x11(&self) -> bool {
        false
    }

    fn started(&mut self, compositor: &mut Compositor) {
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
        self.painter.look.scale = scale;
        let clock = ZonedDateTime::now();
        compositor.redraw_after(until_next_minute(&clock));
        let mut scene = Scene::default();
        let need = Need {
            is_offered: compositor.is_touched(),
            is_typing: self.conversation.is_asking(),
        };
        let strokes = self.keyboard.follow(screen, need);
        screen_keyboard::send(compositor, strokes);
        let layout = &compositor.preferences().keyboard_layout;
        self.keyboard.paint(layout, &mut self.painter, &mut scene);
        self.pictures.paint(
            &self.conversation,
            &picture::Around {
                screen: self.keyboard.room(),
                clock: &clock,
                hovered: self.hovered,
                is_desktop_list_open: self.is_desktop_list_open,
                is_caps_lock_on: compositor.is_caps_lock_on(),
            },
            &mut self.painter,
            &mut scene,
        );
        let wallpaper = self.background.wallpaper(screen, false, &self.painter);
        scene.picture(&wallpaper, Rect::from_size(screen), 1.0);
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
        } else if let Some(target) = self.pressed.take().filter(|pressed| Some(*pressed) == target) {
            self.use_target(target);
        } else {
            self.is_desktop_list_open = false;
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
        self.is_desktop_list_open = false;
        let message = self.conversation.key(press);
        self.send(message);
    }

    /// Ignores shortcuts, since nothing can be started before somebody logs in.
    fn action(&mut self, _compositor: &mut Compositor, _action: ShellAction) {}
}

/// Lists the ways to leave with their symbols, from the right.
const POWER_BUTTONS: [(PowerAction, &str); 3] = [
    (PowerAction::PowerOff, "system-shutdown-symbolic"),
    (PowerAction::Restart, "system-reboot-symbolic"),
    (PowerAction::Suspend, "weather-clear-night-symbolic"),
];
