//! A keyboard on the screen for computers that have only a touchscreen.

mod keys;

use rmutter::{Compositor, Finger, KeyNames, Keysym, Texture};
use rtk::{Align, Point, Rect, Size, TextStyle};
use tracing::warn;

use self::keys::{Key, Modifier};
use crate::{
    painter::{Cached, Look, Painter, SMALL_TEXT_SIZE},
    scene::Scene,
    targets::Target,
};

/// Share of the screen height that the keyboard takes.
const HEIGHT_SHARE: f32 = 0.36;
const MIN_HEIGHT: f32 = 200.0;
const MAX_HEIGHT: f32 = 340.0;

/// What holds down a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presser {
    Pointer,
    Finger(Finger),
}

/// A key that goes down or up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stroke {
    pub code: u32,
    pub is_pressed: bool,
}

/// How long a modifier works after it was tapped.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Latch {
    #[default]
    Off,
    /// For the next key.
    Once,
    /// Until it is tapped again.
    Locked,
}

impl Latch {
    fn next(self) -> Self {
        match self {
            Latch::Off => Latch::Once,
            Latch::Once => Latch::Locked,
            Latch::Locked => Latch::Off,
        }
    }
}

type Latches = [Latch; Modifier::ALL.len()];

/// The keys that are down, in the order they were pressed.
#[derive(Debug)]
struct Held {
    presser: Presser,
    codes: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq)]
struct Content {
    look: Look,
    size: Size,
    layout: (String, String),
    latches: Latches,
    /// The key that is held down.
    pressed: Option<u32>,
}

/// Why the keyboard can be of use now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Need {
    /// Whether the user has no other keyboard at hand.
    pub is_offered: bool,
    /// Whether text can be typed.
    pub is_typing: bool,
}

#[derive(Default)]
pub struct ScreenKeyboard {
    is_open: bool,
    /// Whether the user asked for the keyboard, and not only went to a text.
    is_invited: bool,
    need: Need,
    screen: Size,
    latches: Latches,
    held: Option<Held>,
    /// The names of the keys for a layout, or nothing when it could not be loaded.
    names: Option<((String, String), Option<KeyNames>)>,
    picture: Cached<Content>,
}

/// Returns what stands on a key that types a character.
fn label(symbol: Keysym) -> String {
    let mark = match symbol {
        Keysym::dead_grave => '`',
        Keysym::dead_acute => '´',
        Keysym::dead_circumflex => '^',
        Keysym::dead_tilde => '~',
        Keysym::dead_diaeresis => '¨',
        Keysym::dead_cedilla => '¸',
        Keysym::dead_caron => 'ˇ',
        Keysym::dead_abovering => '°',
        Keysym::dead_macron => '¯',
        Keysym::dead_breve => '˘',
        Keysym::dead_ogonek => '˛',
        Keysym::dead_doubleacute => '˝',
        _ => {
            return symbol
                .key_char()
                .filter(|mark| !mark.is_control())
                .map(String::from)
                .unwrap_or_default();
        }
    };
    mark.to_string()
}

impl ScreenKeyboard {
    pub fn is_open(&self) -> bool {
        self.is_open
    }

    pub fn is_invited(&self) -> bool {
        self.is_invited
    }

    pub fn is_offered(&self) -> bool {
        self.need.is_offered
    }

    fn size(&self) -> Size {
        let height = (self.screen.height * HEIGHT_SHARE).clamp(MIN_HEIGHT, MAX_HEIGHT);
        Size::new(self.screen.width, height.round())
    }

    /// Returns how much of the screen the keyboard covers.
    pub fn height(&self) -> f32 {
        if self.is_open { self.size().height } else { 0.0 }
    }

    fn area(&self) -> Rect {
        let height = self.height();
        Rect::new(0.0, self.screen.height - height, self.screen.width, height)
    }

    /// Returns what the keyboard leaves free.
    pub fn room(&self) -> Size {
        Size::new(self.screen.width, self.screen.height - self.height())
    }

    pub fn covers(&self, position: Point) -> bool {
        self.is_open && self.area().contains(position)
    }

    /// Appears when somebody without another keyboard gets to a text, and leaves with the text.
    #[must_use = "programs have to know which keys went up"]
    pub fn follow(&mut self, screen: Size, need: Need) -> Vec<Stroke> {
        let before = std::mem::replace(&mut self.need, need);
        self.screen = screen;
        let is_wanted = |need: Need| need.is_offered && need.is_typing;
        if is_wanted(need) && !is_wanted(before) {
            self.is_open = true;
        }
        if before.is_typing && !need.is_typing {
            return self.hide();
        }
        Vec::new()
    }

    /// Comes back after the user hid it and touched the text again.
    pub fn text_touched(&mut self) {
        self.is_open |= self.need.is_offered && self.need.is_typing;
    }

    /// Appears because the user wants to type in the desktop itself.
    pub fn invite(&mut self) {
        if self.need.is_offered {
            self.is_open = true;
            self.is_invited = true;
        }
    }

    #[must_use = "programs have to know which keys went up"]
    pub fn toggle(&mut self) -> Vec<Stroke> {
        if self.is_open {
            return self.hide();
        }
        self.is_open = true;
        self.is_invited = true;
        Vec::new()
    }

    fn hide(&mut self) -> Vec<Stroke> {
        self.is_open = false;
        self.is_invited = false;
        self.latches = Latches::default();
        self.release_held()
    }

    fn release_held(&mut self) -> Vec<Stroke> {
        let codes = self.held.take().map(|held| held.codes).unwrap_or_default();
        let up = |code| Stroke {
            code,
            is_pressed: false,
        };
        codes.into_iter().rev().map(up).collect()
    }

    /// Reacts to a press and returns the keys that change, or nothing when it is not on the keyboard.
    pub fn press(&mut self, presser: Presser, position: Point) -> Option<Vec<Stroke>> {
        if !self.covers(position) {
            return None;
        }
        // Fast fingers press the next key before they leave the last one.
        let mut strokes = self.release_held();
        let inside = Point::new(position.x, position.y - self.area().y);
        match keys::key_at(self.size(), inside) {
            Some(Key::Letter(code) | Key::Named(code, _) | Key::Arrow(code, _)) => {
                let codes = self.with_modifiers(code);
                strokes.extend(codes.iter().map(|code| Stroke {
                    code: *code,
                    is_pressed: true,
                }));
                self.held = Some(Held { presser, codes });
            }
            Some(Key::Modifier(modifier)) => {
                let latch = &mut self.latches[modifier as usize];
                *latch = latch.next();
            }
            Some(Key::Hide) => strokes.extend(self.hide()),
            None => {}
        }
        Some(strokes)
    }

    /// Returns a key after the modifiers for it, and ends those that were for one key only.
    fn with_modifiers(&mut self, code: u32) -> Vec<u32> {
        let mut codes = Vec::new();
        for modifier in Modifier::ALL {
            let latch = &mut self.latches[modifier as usize];
            if *latch != Latch::Off {
                codes.push(modifier.code());
            }
            if *latch == Latch::Once {
                *latch = Latch::Off;
            }
        }
        codes.push(code);
        codes
    }

    pub fn release(&mut self, presser: Presser) -> Vec<Stroke> {
        if self.held.as_ref().is_some_and(|held| held.presser == presser) {
            return self.release_held();
        }
        Vec::new()
    }

    /// Draws the keyboard in front of everything that is added to the scene later.
    pub fn paint(&mut self, layout: &(String, String), painter: &mut Painter, scene: &mut Scene) {
        if !self.is_open {
            return;
        }
        if self.names.as_ref().is_none_or(|(loaded, _)| loaded != layout) {
            let names = KeyNames::load(layout);
            if names.is_none() {
                warn!(?layout, "The keys on the screen have no names in this layout");
            }
            self.names = Some((layout.clone(), names));
        }
        let content = Content {
            look: painter.look,
            size: self.size(),
            layout: layout.clone(),
            latches: self.latches,
            pressed: self.held.as_ref().and_then(|held| held.codes.last().copied()),
        };
        let names = self.names.as_ref().and_then(|(_, names)| names.as_ref());
        let texture = self.picture.get(content, |content| draw(content, names, painter));
        let area = self.area();
        scene.picture(&texture, area, 1.0);
        scene.target(area, Target::Surface);
    }
}

/// Passes on what the keyboard on the screen typed.
pub fn send(compositor: &mut Compositor, strokes: Vec<Stroke>) {
    for stroke in strokes {
        compositor.send_key(stroke.code, stroke.is_pressed);
    }
}

fn draw(content: &Content, names: Option<&KeyNames>, painter: &mut Painter) -> Texture {
    const KEY_GAP: f32 = 3.0;
    const KEY_RADIUS: f32 = 8.0;
    const LETTER_SIZE: f32 = 20.0;
    const SYMBOL_SIZE: f32 = 16.0;
    let palette = painter.palette();
    let mut canvas = painter.canvas(content.size);
    canvas.fill(Rect::from_size(content.size), palette.window);
    let is_on = |modifier: Modifier| content.latches[modifier as usize] != Latch::Off;
    let (is_shifted, is_alternate) = (is_on(Modifier::Shift), is_on(Modifier::Alternate));
    for (key, place) in keys::places(content.size) {
        let shape = place.inset(KEY_GAP);
        let (background, ink) = match key {
            Key::Modifier(modifier) if is_on(modifier) => (palette.accent, palette.accent_text),
            Key::Letter(code) | Key::Named(code, _) | Key::Arrow(code, _) if content.pressed == Some(code) => {
                (palette.control_hover, palette.text)
            }
            Key::Letter(_) | Key::Named(..) | Key::Arrow(..) => (palette.control, palette.text),
            Key::Modifier(_) | Key::Hide => (palette.card, palette.text),
        };
        canvas.fill_rounded(shape, KEY_RADIUS, background);
        let small = TextStyle::new(SMALL_TEXT_SIZE, ink).align(Align::Center);
        let is_locked = |modifier: Modifier| content.latches[modifier as usize] == Latch::Locked;
        match key {
            Key::Letter(code) => {
                let symbol = names.map(|names| names.symbol(code, is_shifted, is_alternate));
                let style = TextStyle::new(LETTER_SIZE, ink).align(Align::Center);
                let text = symbol.map(label).unwrap_or_default();
                painter.text.draw(&mut canvas, &text, shape, style);
            }
            Key::Arrow(_, symbol) => {
                let rect = Rect::centered_at(shape.center(), Size::new(SYMBOL_SIZE, SYMBOL_SIZE));
                painter.symbol(&mut canvas, symbol, rect, ink);
            }
            Key::Modifier(modifier) if is_locked(modifier) => {
                let text = format!("{} Lock", modifier.name());
                painter.text.draw(&mut canvas, &text, shape, small);
            }
            Key::Modifier(modifier) => painter.text.draw(&mut canvas, modifier.name(), shape, small),
            Key::Named(_, name) => painter.text.draw(&mut canvas, name, shape, small),
            Key::Hide => painter.text.draw(&mut canvas, "Hide", shape, small),
        }
    }
    Texture::new(&canvas)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Size = Size::new(1000.0, 800.0);
    const KEY_Q: u32 = 24;
    const KEY_W: u32 = 25;
    const TYPING: Need = Need {
        is_offered: true,
        is_typing: true,
    };

    fn open_keyboard() -> ScreenKeyboard {
        let mut keyboard = ScreenKeyboard::default();
        assert!(keyboard.follow(SCREEN, TYPING).is_empty());
        assert!(keyboard.is_open());
        keyboard
    }

    /// Returns the middle of a key on the screen.
    fn place_of(keyboard: &ScreenKeyboard, wanted: Key) -> Point {
        let places = keys::places(keyboard.size());
        let (_, rect) = places.iter().find(|(key, _)| *key == wanted).expect("the key exists");
        Point::new(rect.center().x, rect.center().y + keyboard.area().y)
    }

    fn tap(keyboard: &mut ScreenKeyboard, key: Key) -> Vec<(u32, bool)> {
        let place = place_of(keyboard, key);
        let mut strokes = keyboard
            .press(Presser::Pointer, place)
            .expect("the key is on the keyboard");
        strokes.extend(keyboard.release(Presser::Pointer));
        strokes.iter().map(|stroke| (stroke.code, stroke.is_pressed)).collect()
    }

    #[test]
    fn shift_works_for_one_key_and_locks_after_two_taps() {
        let mut keyboard = open_keyboard();
        let shift = Modifier::Shift.code();
        let small = [(KEY_Q, true), (KEY_Q, false)];
        let large = [(shift, true), (KEY_Q, true), (KEY_Q, false), (shift, false)];
        assert!(tap(&mut keyboard, Key::Modifier(Modifier::Shift)).is_empty());
        assert_eq!(tap(&mut keyboard, Key::Letter(KEY_Q)), large);
        assert_eq!(tap(&mut keyboard, Key::Letter(KEY_Q)), small);
        tap(&mut keyboard, Key::Modifier(Modifier::Shift));
        tap(&mut keyboard, Key::Modifier(Modifier::Shift));
        assert_eq!(tap(&mut keyboard, Key::Letter(KEY_Q)), large);
        assert_eq!(tap(&mut keyboard, Key::Letter(KEY_Q)), large);
        tap(&mut keyboard, Key::Modifier(Modifier::Shift));
        assert_eq!(tap(&mut keyboard, Key::Letter(KEY_Q)), small);
    }

    #[test]
    fn two_thumbs_type_one_key_after_the_other() {
        let mut keyboard = open_keyboard();
        let (left, right) = (
            place_of(&keyboard, Key::Letter(KEY_Q)),
            place_of(&keyboard, Key::Letter(KEY_W)),
        );
        let stroke = |code, is_pressed| Stroke { code, is_pressed };
        let (first, second) = (Presser::Finger(Some(0).into()), Presser::Finger(Some(1).into()));
        assert_eq!(keyboard.press(first, left), Some(vec![stroke(KEY_Q, true)]));
        assert_eq!(
            keyboard.press(second, right),
            Some(vec![stroke(KEY_Q, false), stroke(KEY_W, true)])
        );
        assert!(keyboard.release(first).is_empty());
        assert_eq!(keyboard.release(second), [stroke(KEY_W, false)]);
    }

    #[test]
    fn no_key_stays_down_when_the_keyboard_goes_away() {
        let mut keyboard = open_keyboard();
        let place = place_of(&keyboard, Key::Letter(KEY_Q));
        keyboard.press(Presser::Pointer, place);
        let strokes = keyboard.follow(SCREEN, Need::default());
        assert!(!keyboard.is_open());
        assert_eq!(
            strokes,
            [Stroke {
                code: KEY_Q,
                is_pressed: false
            }]
        );
    }

    #[test]
    fn it_stays_hidden_until_the_next_text() {
        let mut keyboard = open_keyboard();
        tap(&mut keyboard, Key::Hide);
        assert!(keyboard.follow(SCREEN, TYPING).is_empty());
        assert!(!keyboard.is_open());
        assert!(keyboard.follow(SCREEN, Need::default()).is_empty());
        assert!(keyboard.follow(SCREEN, TYPING).is_empty());
        assert!(keyboard.is_open());
    }

    #[test]
    fn touching_the_text_brings_it_back() {
        let mut keyboard = open_keyboard();
        tap(&mut keyboard, Key::Hide);
        keyboard.text_touched();
        assert!(keyboard.is_open());
        assert!(keyboard.follow(SCREEN, Need::default()).is_empty());
        keyboard.text_touched();
        assert!(!keyboard.is_open(), "there is no text");
    }

    #[test]
    fn only_the_user_invites_it() {
        let mut keyboard = open_keyboard();
        assert!(!keyboard.is_invited());
        assert!(keyboard.toggle().is_empty());
        assert!(!keyboard.is_open());
        keyboard.invite();
        assert!(keyboard.is_open() && keyboard.is_invited());
    }

    #[test]
    fn it_does_not_appear_for_people_with_a_keyboard() {
        let mut keyboard = ScreenKeyboard::default();
        let need = Need {
            is_offered: false,
            is_typing: true,
        };
        assert!(keyboard.follow(SCREEN, need).is_empty());
        assert!(!keyboard.is_open());
    }

    #[test]
    fn marks_for_the_next_letter_can_be_seen() {
        assert_eq!(label(Keysym::dead_acute), "´");
        assert_eq!(label(Keysym::adiaeresis), "ä");
        assert_eq!(label(Keysym::NoSymbol), "");
    }
}
