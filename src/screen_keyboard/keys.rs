//! Which keys the keyboard has and where they are.

use rtk::{Point, Rect, Size};

/// Codes that the keys have in keyboard layouts.
mod code {
    pub const ESCAPE: u32 = 9;
    pub const DIGIT_1: u32 = 10;
    pub const EQUAL: u32 = 21;
    pub const BACKSPACE: u32 = 22;
    pub const TAB: u32 = 23;
    pub const Q: u32 = 24;
    pub const RIGHT_BRACKET: u32 = 35;
    pub const ENTER: u32 = 36;
    pub const CONTROL: u32 = 37;
    pub const A: u32 = 38;
    pub const APOSTROPHE: u32 = 48;
    pub const GRAVE: u32 = 49;
    pub const SHIFT: u32 = 50;
    pub const BACKSLASH: u32 = 51;
    pub const Z: u32 = 52;
    pub const SLASH: u32 = 61;
    pub const ALT: u32 = 64;
    pub const SPACE: u32 = 65;
    /// The key between Shift and Z that many countries have.
    pub const NEXT_TO_SHIFT: u32 = 94;
    pub const ALTERNATE: u32 = 108;
    pub const UP: u32 = 111;
    pub const LEFT: u32 = 113;
    pub const RIGHT: u32 = 114;
    pub const DOWN: u32 = 116;
}

/// A key that changes what the next one does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modifier {
    Control,
    Alt,
    Alternate,
    Shift,
}

impl Modifier {
    pub const ALL: [Modifier; 4] = [Modifier::Control, Modifier::Alt, Modifier::Alternate, Modifier::Shift];

    pub fn code(self) -> u32 {
        match self {
            Modifier::Shift => code::SHIFT,
            Modifier::Control => code::CONTROL,
            Modifier::Alt => code::ALT,
            Modifier::Alternate => code::ALTERNATE,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Modifier::Shift => "Shift",
            Modifier::Control => "Ctrl",
            Modifier::Alt => "Alt",
            Modifier::Alternate => "AltGr",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// A key whose name depends on the layout.
    Letter(u32),
    /// A key that has the same name everywhere.
    Named(u32, &'static str),
    /// A key that shows a symbol.
    Arrow(u32, &'static str),
    Modifier(Modifier),
    Hide,
}

/// Widths are shares of a row, which is as wide as 15 letters.
type Row = Vec<(Key, f32)>;

const ROW_WIDTH: f32 = 15.0;
const ROW_COUNT: usize = 5;
const LETTER_WIDTH: f32 = 1.0;
const SMALL_WIDTH: f32 = 1.5;
const WIDE_WIDTH: f32 = 2.0;
const ENTER_WIDTH: f32 = 2.5;
const SPACE_WIDTH: f32 = 5.0;

fn letters(first: u32, last: u32) -> impl Iterator<Item = (Key, f32)> {
    (first..=last).map(|code| (Key::Letter(code), LETTER_WIDTH))
}

pub fn rows() -> [Row; ROW_COUNT] {
    let letter = |code| std::iter::once((Key::Letter(code), LETTER_WIDTH));
    let named = |code, name, width| std::iter::once((Key::Named(code, name), width));
    let modifier = |modifier, width| std::iter::once((Key::Modifier(modifier), width));
    let arrow = |code, symbol| (Key::Arrow(code, symbol), LETTER_WIDTH);
    [
        letter(code::GRAVE)
            .chain(letters(code::DIGIT_1, code::EQUAL))
            .chain(named(code::BACKSPACE, "Backspace", WIDE_WIDTH))
            .collect(),
        named(code::TAB, "Tab", SMALL_WIDTH)
            .chain(letters(code::Q, code::RIGHT_BRACKET))
            .chain([(Key::Letter(code::BACKSLASH), SMALL_WIDTH)])
            .collect(),
        named(code::ESCAPE, "Esc", SMALL_WIDTH)
            .chain(letters(code::A, code::APOSTROPHE))
            .chain(named(code::ENTER, "Enter", ENTER_WIDTH))
            .collect(),
        modifier(Modifier::Shift, WIDE_WIDTH)
            .chain(letter(code::NEXT_TO_SHIFT))
            .chain(letters(code::Z, code::SLASH))
            .chain(modifier(Modifier::Shift, WIDE_WIDTH))
            .collect(),
        modifier(Modifier::Control, SMALL_WIDTH)
            .chain(modifier(Modifier::Alt, SMALL_WIDTH))
            .chain(named(code::SPACE, "", SPACE_WIDTH))
            .chain(modifier(Modifier::Alternate, SMALL_WIDTH))
            .chain([
                arrow(code::LEFT, "go-previous-symbolic"),
                arrow(code::UP, "go-up-symbolic"),
                arrow(code::DOWN, "go-down-symbolic"),
                arrow(code::RIGHT, "go-next-symbolic"),
                (Key::Hide, SMALL_WIDTH),
            ])
            .collect(),
    ]
}

/// Returns the keys with their places, which leave no free space between them.
pub fn places(size: Size) -> Vec<(Key, Rect)> {
    /// Wider keys would be too far apart for the fingers.
    const MAX_LETTER_WIDTH: f32 = 88.0;
    let letter_width = (size.width / ROW_WIDTH).min(MAX_LETTER_WIDTH);
    let height = size.height / ROW_COUNT as f32;
    let start = (size.width - letter_width * ROW_WIDTH) / 2.0;
    let mut places = Vec::new();
    for (index, row) in rows().into_iter().enumerate() {
        let mut x = start;
        for (key, share) in row {
            let width = share * letter_width;
            places.push((key, Rect::new(x, index as f32 * height, width, height)));
            x += width;
        }
    }
    places
}

pub fn key_at(size: Size, position: Point) -> Option<Key> {
    let mut places = places(size).into_iter();
    places.find(|(_, rect)| rect.contains(position)).map(|(key, _)| key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_rows_are_equally_wide() {
        for row in rows() {
            assert_eq!(row.iter().map(|(_, width)| width).sum::<f32>(), ROW_WIDTH);
        }
    }

    #[test]
    fn a_touch_between_two_keys_still_hits_one() {
        let size = Size::new(1000.0, 300.0);
        for x in (1..1000).map(|x| x as f32) {
            assert!(key_at(size, Point::new(x, 150.0)).is_some(), "nothing at {x}");
        }
    }
}
