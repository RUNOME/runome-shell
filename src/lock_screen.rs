//! What a locked desktop shows: the time, and the question for the password.

use jiff::ZonedDateTime;
use nix::unistd::{User, getuid};
use rmutter::{KeyPress, Keysym, Texture};
use rtk::{Align, Point, Rect, Size, TextStyle, Weight};
use zeroize::Zeroizing;

use crate::{
    dialog_parts::{Spoken, SpokenField},
    painter::{Cached, Look, Painter},
    portraits::Portraits,
    prompt::{Entered, Prompt, PromptPicture, draw_round_button},
    scene::Scene,
    session::has_other_users,
    targets::Target,
    typing,
    unlock::Answer,
};

const CLOCK_TEXT_SIZE: f32 = 96.0;
const DATE_TEXT_SIZE: f32 = 24.0;
const CLOCK_SIZE: Size = Size::new(640.0, 170.0);
const CLOCK_HEIGHT: f32 = 120.0;
/// Where the middle of the clock is, as a share of the screen height.
const CLOCK_POSITION: f32 = 0.35;
/// How dark the wallpaper behind the text gets.
const SHADE_OPACITY: f32 = 0.45;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// Only the time shows until the user does something.
    Clock,
    Asking,
    Checking,
}

pub struct LockScreen {
    stage: Stage,
    password: Zeroizing<String>,
    /// Whether the password can be read on the screen.
    is_revealed: bool,
    message: String,
    user: LockedUser,
    portraits: Portraits,
    /// Whether somebody else may want to log in.
    is_shared: bool,
    switch_button: Cached<(Look, bool)>,
    clock: Cached<(Look, String, String)>,
    prompt: PromptPicture,
}

/// The desktop around the lock screen.
pub struct Surroundings<'a> {
    pub screen: Size,
    /// The part of the screen that nothing covers.
    pub room: Size,
    pub now: &'a ZonedDateTime,
    pub is_24h: bool,
    pub is_caps_lock_on: bool,
    pub wallpaper: &'a Texture,
    pub shade: &'a Texture,
    pub hovered: Option<Target>,
}

/// Who locked the desktop.
#[derive(Clone, Debug, Default)]
pub struct LockedUser {
    pub account: String,
    /// The name people use, which is the account name without a better one.
    full_name: String,
}

impl LockedUser {
    /// Returns who uses this desktop.
    pub fn current() -> Self {
        let Some(user) = User::from_uid(getuid()).ok().flatten() else {
            return Self::default();
        };
        let details = user.gecos.to_string_lossy().into_owned();
        let full_name = details.split(',').next().unwrap_or_default().trim();
        Self {
            full_name: if full_name.is_empty() { &user.name } else { full_name }.to_owned(),
            account: user.name,
        }
    }
}

impl LockScreen {
    pub fn new(user: LockedUser, portraits: Portraits) -> Self {
        Self {
            stage: Stage::Clock,
            password: typing::empty_text(),
            is_revealed: false,
            message: String::new(),
            user,
            portraits,
            is_shared: has_other_users(),
            switch_button: Cached::default(),
            clock: Cached::default(),
            prompt: PromptPicture::default(),
        }
    }

    /// Shows the question for the password.
    pub fn ask(&mut self) {
        if self.stage == Stage::Clock {
            self.stage = Stage::Asking;
        }
    }

    /// Returns whether the question for the password shows.
    pub fn is_asking(&self) -> bool {
        self.stage != Stage::Clock
    }

    /// Reacts to a key and returns the password once it is complete.
    pub fn key(&mut self, press: KeyPress) -> Option<Zeroizing<String>> {
        if self.stage == Stage::Checking {
            return None;
        }
        match press.key {
            Keysym::Escape => {
                self.password = typing::empty_text();
                self.is_revealed = false;
                self.message.clear();
                self.stage = Stage::Clock;
                return None;
            }
            Keysym::Return | Keysym::KP_Enter if self.stage == Stage::Asking => return self.submit(),
            _ => typing::edit(&mut self.password, press),
        }
        self.stage = Stage::Asking;
        None
    }

    fn submit(&mut self) -> Option<Zeroizing<String>> {
        if self.stage != Stage::Asking {
            return None;
        }
        self.message.clear();
        self.is_revealed = false;
        self.stage = Stage::Checking;
        Some(typing::take(&mut self.password))
    }

    /// Reacts to a click and returns the password once it is complete.
    pub fn clicked(&mut self, target: Option<Target>) -> Option<Zeroizing<String>> {
        match target {
            Some(Target::SubmitAnswer) => return self.submit(),
            Some(Target::RevealAnswer) => self.is_revealed = !self.is_revealed,
            _ => self.ask(),
        }
        None
    }

    /// Reacts to the password check and returns whether the screen opens.
    pub fn answered(&mut self, answer: Answer) -> bool {
        match answer {
            Answer::Right => true,
            Answer::Wrong(message) => {
                self.message = message;
                self.stage = Stage::Asking;
                false
            }
        }
    }

    /// Returns what the screen says, without the secret.
    pub fn spoken(&self, is_caps_lock_on: bool) -> Spoken {
        let field = SpokenField {
            name: self.hint().to_owned(),
            entered: Entered::Dots(self.password.chars().count()),
        };
        Spoken {
            field: self.is_asking().then_some(field),
            note: self.note(is_caps_lock_on),
            ..Spoken::new("Locked", self.user.full_name.clone(), "")
        }
    }

    fn hint(&self) -> &'static str {
        if self.stage == Stage::Checking {
            "Checking…"
        } else {
            "Password"
        }
    }

    fn note(&self, is_caps_lock_on: bool) -> String {
        if self.message.is_empty() && is_caps_lock_on {
            "Caps Lock is on".to_owned()
        } else {
            self.message.clone()
        }
    }

    pub fn paint(&mut self, around: &Surroundings<'_>, painter: &mut Painter, scene: &mut Scene) {
        self.portraits.refresh();
        if self.is_shared && self.is_asking() {
            self.paint_switch_button(around, painter, scene);
        }
        let whole = Rect::from_size(around.screen);
        let room = around.room;
        let middle = |y: f32| Point::new((room.width / 2.0).round(), y.round());
        if self.stage == Stage::Clock {
            let time = around
                .now
                .strftime(if around.is_24h { "%H:%M" } else { "%-I:%M" })
                .to_string();
            let date = around.now.strftime("%A, %B %-d").to_string();
            let texture = self.clock.get((painter.look, time, date), |(_, time, date)| {
                draw_clock(time, date, painter)
            });
            let rect = Rect::centered_at(middle(room.height * CLOCK_POSITION), CLOCK_SIZE);
            scene.picture(&texture, rect, 1.0);
        } else {
            let content = Prompt {
                look: painter.look,
                portrait: self.portraits.get(&self.user.account).cloned(),
                title: self.user.full_name.clone(),
                hint: self.hint().to_owned(),
                entered: if self.is_revealed {
                    Entered::Text(self.password.to_string())
                } else {
                    Entered::Dots(self.password.chars().count())
                },
                message: self.note(around.is_caps_lock_on),
                is_asking: self.stage == Stage::Asking,
                is_secret: true,
                can_go_back: false,
                hovered: around.hovered,
            };
            self.prompt.paint(content, room, painter, scene);
        }
        scene.picture(around.shade, whole, SHADE_OPACITY);
        scene.picture(around.wallpaper, whole, 1.0);
    }
}

impl LockScreen {
    fn paint_switch_button(&mut self, around: &Surroundings<'_>, painter: &mut Painter, scene: &mut Scene) {
        const SIZE: f32 = 48.0;
        const EDGE_GAP: f32 = 32.0;
        let is_lit = around.hovered == Some(Target::SwitchUser);
        let texture = self.switch_button.get((painter.look, is_lit), |_| {
            let size = Size::new(SIZE, SIZE);
            let mut canvas = painter.canvas(size);
            draw_round_button(
                &mut canvas,
                painter,
                Rect::from_size(size),
                "system-users-symbolic",
                is_lit,
            );
            Texture::new(&canvas)
        });
        let room = around.room;
        let corner = Rect::new(room.width - EDGE_GAP - SIZE, room.height - EDGE_GAP - SIZE, SIZE, SIZE);
        scene.picture(&texture, corner, 1.0);
        scene.target(corner, Target::SwitchUser);
    }
}

fn draw_clock(time: &str, date: &str, painter: &mut Painter) -> Texture {
    let palette = painter.dark_palette();
    let mut canvas = painter.canvas(CLOCK_SIZE);
    let time_rect = Rect::new(0.0, 0.0, CLOCK_SIZE.width, CLOCK_HEIGHT);
    let date_rect = Rect::new(0.0, CLOCK_HEIGHT, CLOCK_SIZE.width, CLOCK_SIZE.height - CLOCK_HEIGHT);
    let large = TextStyle::new(CLOCK_TEXT_SIZE, palette.text).weight(Weight::Heavy);
    painter
        .text
        .draw(&mut canvas, time, time_rect, large.align(Align::Center));
    let small = TextStyle::new(DATE_TEXT_SIZE, palette.text).align(Align::Center);
    painter.text.draw(&mut canvas, date, date_rect, small);
    Texture::new(&canvas)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(key: Keysym, character: Option<char>) -> KeyPress {
        KeyPress { key, character }
    }

    fn typed(screen: &mut LockScreen, text: &str) {
        for character in text.chars() {
            assert!(screen.key(press(Keysym::a, Some(character))).is_none());
        }
    }

    #[test]
    fn the_first_key_already_counts() {
        let mut screen = LockScreen::new(LockedUser::default(), Portraits::default());
        typed(&mut screen, "pässs");
        screen.key(press(Keysym::BackSpace, None));
        let password = screen
            .key(press(Keysym::Return, None))
            .expect("the password is complete");
        assert_eq!(password.as_str(), "päss");
        assert!(screen.password.is_empty());
    }

    #[test]
    fn nothing_is_typed_while_a_password_is_checked() {
        let mut screen = LockScreen::new(LockedUser::default(), Portraits::default());
        typed(&mut screen, "one");
        assert!(screen.key(press(Keysym::Return, None)).is_some());
        assert!(screen.key(press(Keysym::Return, None)).is_none());
        typed(&mut screen, "two");
        assert!(!screen.answered(Answer::Wrong("No".to_owned())));
        assert!(screen.password.is_empty());
        assert!(screen.answered(Answer::Right));
    }

    #[test]
    fn the_password_shows_until_it_is_sent() {
        let mut screen = LockScreen::new(LockedUser::default(), Portraits::default());
        typed(&mut screen, "one");
        assert!(screen.clicked(Some(Target::RevealAnswer)).is_none() && screen.is_revealed);
        let password = screen.clicked(Some(Target::SubmitAnswer));
        assert_eq!(password.as_deref().map(String::as_str), Some("one"));
        assert!(!screen.is_revealed);
        assert!(
            screen.clicked(Some(Target::SubmitAnswer)).is_none(),
            "one check at a time"
        );
    }

    #[test]
    fn enter_on_the_clock_only_shows_the_question() {
        let mut screen = LockScreen::new(LockedUser::default(), Portraits::default());
        assert!(screen.key(press(Keysym::Return, None)).is_none());
        assert_eq!(screen.stage, Stage::Asking);
        screen.key(press(Keysym::Escape, None));
        assert_eq!(screen.stage, Stage::Clock);
    }
}
