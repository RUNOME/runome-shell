//! Text that may be a password while it is typed.

use rmutter::{KeyPress, Keysym};
use zeroize::Zeroizing;

/// Room for a long password without letting stuck keys fill the memory.
pub const MAX_CHARACTERS: usize = 512;

/// Reserves all the room at once, so no copies of a password stay behind in memory.
pub fn empty_text() -> Zeroizing<String> {
    Zeroizing::new(String::with_capacity(MAX_CHARACTERS * char::MAX.len_utf8()))
}

/// Adds the typed character or removes the last one.
pub fn edit(text: &mut Zeroizing<String>, press: KeyPress) {
    if press.key == Keysym::BackSpace {
        text.pop();
        return;
    }
    let has_room = text.chars().count() < MAX_CHARACTERS;
    text.extend(press.character.filter(|_| has_room));
}

/// Returns the typed text and leaves an empty one.
pub fn take(text: &mut Zeroizing<String>) -> Zeroizing<String> {
    std::mem::replace(text, empty_text())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stuck_key_stops_at_the_limit_without_moving_the_text() {
        let mut text = empty_text();
        let start = text.as_ptr();
        let press = KeyPress {
            key: Keysym::a,
            character: Some(char::MAX),
        };
        for _ in 0..=MAX_CHARACTERS {
            edit(&mut text, press);
        }
        assert_eq!(text.chars().count(), MAX_CHARACTERS);
        assert_eq!(text.as_ptr(), start, "the text was copied");
    }
}
