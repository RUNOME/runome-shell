//! What a locked desktop shows: the time, and the question for the password.

use jiff::ZonedDateTime;
use nix::unistd::{User, getuid};
use rmutter::{KeyPress, Keysym, Texture};
use rtk::{Align, Point, Rect, Size, TextStyle, Weight};
use zeroize::Zeroizing;

use crate::{
    painter::{Cached, Look, Painter, SMALL_TEXT_SIZE, TEXT_SIZE},
    scene::Scene,
    unlock::Answer,
};

const CLOCK_TEXT_SIZE: f32 = 96.0;
const DATE_TEXT_SIZE: f32 = 24.0;
const CLOCK_SIZE: Size = Size::new(640.0, 170.0);
const CLOCK_HEIGHT: f32 = 120.0;
/// Where the middle of the clock is, as a share of the screen height.
const CLOCK_POSITION: f32 = 0.35;
const PROMPT_SIZE: Size = Size::new(420.0, 270.0);
const AVATAR_SIZE: f32 = 112.0;
const NAME_HEIGHT: f32 = 44.0;
const NAME_TEXT_SCALE: f32 = 1.3;
const FIELD_SIZE: Size = Size::new(300.0, 44.0);
const MESSAGE_HEIGHT: f32 = 32.0;
/// How dark the wallpaper behind the text gets.
const SHADE_OPACITY: f32 = 0.45;
/// Room for a long password without letting stuck keys fill the memory.
const MAX_PASSWORD_CHARACTERS: usize = 512;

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
    pub now: &'a ZonedDateTime,
    pub is_caps_lock_on: bool,
    pub wallpaper: &'a Texture,
    pub shade: &'a Texture,
}

/// What the question looks like, without the password itself.
#[derive(Clone, Debug, PartialEq)]
struct Prompt {
    look: Look,
    user_name: String,
    character_count: usize,
    is_checking: bool,
    message: String,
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
            password: empty_password(),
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

    /// Reacts to a key and returns the password once it is complete.
    pub fn key(&mut self, press: KeyPress) -> Option<Zeroizing<String>> {
        if self.stage == Stage::Checking {
            return None;
        }
        match press.key {
            Keysym::Escape => {
                self.password = empty_password();
                self.message.clear();
                self.stage = Stage::Clock;
                return None;
            }
            Keysym::Return | Keysym::KP_Enter if self.stage == Stage::Asking => {
                self.message.clear();
                self.stage = Stage::Checking;
                return Some(std::mem::replace(&mut self.password, empty_password()));
            }
            Keysym::BackSpace => {
                self.password.pop();
            }
            _ => {
                let has_room = self.password.chars().count() < MAX_PASSWORD_CHARACTERS;
                self.password.extend(press.character.filter(|_| has_room));
            }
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

    pub fn paint(&mut self, around: &Surroundings<'_>, painter: &mut Painter, scene: &mut Scene) {
        let screen = around.screen;
        let whole = Rect::from_size(screen);
        let middle = |y: f32| Point::new((screen.width / 2.0).round(), y.round());
        if self.stage == Stage::Clock {
            let time = around.now.strftime("%-I:%M").to_string();
            let date = around.now.strftime("%A, %B %-d").to_string();
            let texture = self.clock.get((painter.look, time, date), |(_, time, date)| {
                draw_clock(time, date, painter)
            });
            let rect = Rect::centered_at(middle(screen.height * CLOCK_POSITION), CLOCK_SIZE);
            scene.picture(&texture, rect, 1.0);
        } else {
            let message = match (self.message.is_empty(), around.is_caps_lock_on) {
                (true, true) => "Caps Lock is on".to_owned(),
                _ => self.message.clone(),
            };
            let content = Prompt {
                look: painter.look,
                user_name: self.user_name.clone(),
                character_count: self.password.chars().count(),
                is_checking: self.stage == Stage::Checking,
                message,
            };
            let texture = self.prompt.get(content, |content| draw_prompt(content, painter));
            let rect = Rect::centered_at(middle(screen.height / 2.0), PROMPT_SIZE);
            scene.picture(&texture, rect, 1.0);
        }
        scene.picture(around.shade, whole, SHADE_OPACITY);
        scene.picture(around.wallpaper, whole, 1.0);
    }
}

/// Reserves all the room at once, so no copies of a password stay behind in memory.
fn empty_password() -> Zeroizing<String> {
    Zeroizing::new(String::with_capacity(MAX_PASSWORD_CHARACTERS * char::MAX.len_utf8()))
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

fn draw_prompt(content: &Prompt, painter: &mut Painter) -> Texture {
    const PERSON_SHARE: f32 = 0.5;
    let palette = painter.dark_palette();
    let mut canvas = painter.canvas(PROMPT_SIZE);
    let center_x = PROMPT_SIZE.width / 2.0;
    let avatar_center = Point::new(center_x, AVATAR_SIZE / 2.0);
    canvas.fill_circle(avatar_center, AVATAR_SIZE / 2.0, palette.control_hover);
    let person_size = AVATAR_SIZE * PERSON_SHARE;
    let person = Rect::centered_at(avatar_center, Size::new(person_size, person_size));
    painter.symbol(&mut canvas, "avatar-default-symbolic", person, palette.text);

    let name_rect = Rect::new(0.0, AVATAR_SIZE, PROMPT_SIZE.width, NAME_HEIGHT);
    let name_style = TextStyle::new(TEXT_SIZE * NAME_TEXT_SCALE, palette.text).weight(Weight::Bold);
    let centered = name_style.align(Align::Center);
    painter.text.draw(&mut canvas, &content.user_name, name_rect, centered);

    let field_center = Point::new(center_x, name_rect.bottom() + FIELD_SIZE.height / 2.0);
    let field = Rect::centered_at(field_center, FIELD_SIZE);
    canvas.fill_rounded(field, field.height / 2.0, palette.control_hover);
    if content.is_checking || content.character_count == 0 {
        let hint = if content.is_checking { "Checking…" } else { "Password" };
        let style = TextStyle::new(TEXT_SIZE, palette.dim_text).align(Align::Center);
        painter.text.draw(&mut canvas, hint, field, style);
    } else {
        for center in dot_centers(content.character_count, field) {
            canvas.fill_circle(center, DOT_RADIUS, palette.text);
        }
    }

    let message_rect = Rect::new(
        0.0,
        field.bottom() + MESSAGE_HEIGHT / 2.0,
        PROMPT_SIZE.width,
        MESSAGE_HEIGHT,
    );
    let style = TextStyle::new(SMALL_TEXT_SIZE, palette.text).align(Align::Center);
    painter.text.draw(&mut canvas, &content.message, message_rect, style);
    Texture::new(&canvas)
}

const DOT_RADIUS: f32 = 4.0;

/// Returns one place for each character, as many as fit.
fn dot_centers(count: usize, field: Rect) -> impl Iterator<Item = Point> {
    const DOT_DISTANCE: f32 = 14.0;
    const MARGIN: f32 = 20.0;
    let fitting = ((field.width - MARGIN * 2.0) / DOT_DISTANCE) as usize;
    let shown = count.min(fitting);
    let first_x = field.center().x - shown.saturating_sub(1) as f32 * DOT_DISTANCE / 2.0;
    let y = field.center().y;
    (0..shown).map(move |index| Point::new(first_x + index as f32 * DOT_DISTANCE, y))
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

    #[test]
    fn dots_stay_inside_of_the_field() {
        let field = Rect::from_size(FIELD_SIZE);
        assert_eq!(dot_centers(3, field).count(), 3);
        assert!(dot_centers(MAX_PASSWORD_CHARACTERS, field).all(|center| field.contains(center)));
    }
}
