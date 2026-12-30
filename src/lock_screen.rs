//! What a locked desktop shows: the time, and the question for the password.

use jiff::ZonedDateTime;
use nix::unistd::{User, getuid};
use rmutter::{KeyPress, Keysym, Texture};
use rtk::{Align, Point, Rect, Size, TextStyle, Weight};
use zeroize::Zeroizing;

use crate::{
    dialog_parts::{Spoken, SpokenField},
    painter::{Cached, Look, Painter},
    prompt::{Entered, PROMPT_SIZE, Prompt, draw_prompt},
    scene::Scene,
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
    message: String,
    user_name: String,
    clock: Cached<(Look, String, String)>,
    prompt: Cached<Prompt>,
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
}

/// Returns the full name of the user, or the account name without one.
fn user_name() -> String {
    let user = User::from_uid(getuid()).ok().flatten();
    user.map_or_else(String::new, |user| {
        let details = user.gecos.to_string_lossy().into_owned();
        let full_name = details.split(',').next().unwrap_or_default().trim().to_owned();
        if full_name.is_empty() { user.name } else { full_name }
    })
}

impl LockScreen {
    pub fn new() -> Self {
        Self {
            stage: Stage::Clock,
            password: typing::empty_text(),
            message: String::new(),
            user_name: user_name(),
            clock: Cached::default(),
            prompt: Cached::default(),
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
                self.message.clear();
                self.stage = Stage::Clock;
                return None;
            }
            Keysym::Return | Keysym::KP_Enter if self.stage == Stage::Asking => {
                self.message.clear();
                self.stage = Stage::Checking;
                return Some(typing::take(&mut self.password));
            }
            _ => typing::edit(&mut self.password, press),
        }
        self.stage = Stage::Asking;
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
            ..Spoken::new("Locked", self.user_name.clone(), "")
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
        let screen = around.screen;
        let whole = Rect::from_size(screen);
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
                title: self.user_name.clone(),
                hint: self.hint().to_owned(),
                entered: Entered::Dots(self.password.chars().count()),
                message: self.note(around.is_caps_lock_on),
            };
            let texture = self.prompt.get(content, |content| draw_prompt(content, painter));
            let rect = Rect::centered_at(middle(room.height / 2.0), PROMPT_SIZE);
            scene.picture(&texture, rect, 1.0);
        }
        scene.picture(around.shade, whole, SHADE_OPACITY);
        scene.picture(around.wallpaper, whole, 1.0);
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
        let mut screen = LockScreen::new();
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
        let mut screen = LockScreen::new();
        typed(&mut screen, "one");
        assert!(screen.key(press(Keysym::Return, None)).is_some());
        assert!(screen.key(press(Keysym::Return, None)).is_none());
        typed(&mut screen, "two");
        assert!(!screen.answered(Answer::Wrong("No".to_owned())));
        assert!(screen.password.is_empty());
        assert!(screen.answered(Answer::Right));
    }

    #[test]
    fn enter_on_the_clock_only_shows_the_question() {
        let mut screen = LockScreen::new();
        assert!(screen.key(press(Keysym::Return, None)).is_none());
        assert_eq!(screen.stage, Stage::Asking);
        screen.key(press(Keysym::Escape, None));
        assert_eq!(screen.stage, Stage::Clock);
    }
}
