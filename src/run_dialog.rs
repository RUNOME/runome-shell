//! The question for a command to run.

use rmutter::{KeyPress, Keysym};
use rtk::apps::{complete_program, is_in_path, split_command};

use crate::entry_dialog::Entry;

const TITLE: &str = "Run a Command";
const HINT: &str = "Press ESC to close";
/// Older commands are forgotten.
const MAX_COMMANDS: usize = 100;

/// The commands that ran before, the last one at the end.
#[derive(Clone, Debug, Default)]
pub struct EarlierCommands(Vec<String>);

impl EarlierCommands {
    /// Adds a command, or moves it to the end if it ran before.
    pub fn add(&mut self, command: &str) {
        self.0.retain(|earlier| earlier != command);
        self.0.push(command.to_owned());
        if self.0.len() > MAX_COMMANDS {
            self.0.remove(0);
        }
    }
}

pub struct RunDialog {
    pub entry: Entry,
    earlier: EarlierCommands,
    /// How many commands the user went back.
    steps_back: usize,
}

impl RunDialog {
    pub fn new(earlier: EarlierCommands) -> Self {
        Self {
            entry: Entry::new(TITLE.to_owned(), HINT),
            earlier,
            steps_back: 0,
        }
    }

    pub fn key(&mut self, press: KeyPress) {
        self.entry.message = "";
        match press.key {
            Keysym::Up => self.go_back_to(self.steps_back + 1),
            Keysym::Down => self.go_back_to(self.steps_back.saturating_sub(1)),
            Keysym::Tab => self.complete(),
            _ => self.entry.key(press),
        }
    }

    /// Shows the command that ran so many commands ago, where zero is a new one.
    fn go_back_to(&mut self, steps: usize) {
        let commands = &self.earlier.0;
        self.steps_back = steps.min(commands.len());
        let shown = commands.len() - self.steps_back;
        self.entry.text = commands.get(shown).cloned().unwrap_or_default();
    }

    /// Finishes the name of the program as far as it is clear.
    fn complete(&mut self) {
        let is_program = !self.entry.text.is_empty() && !self.entry.text.contains([' ', '/']);
        if let Some(name) = is_program.then(|| complete_program(&self.entry.text)).flatten() {
            self.entry.text = name;
        }
    }

    /// Returns the words of the command, or says why it cannot run.
    pub fn command(&mut self) -> Option<Vec<String>> {
        let words = split_command(self.entry.text.trim());
        let program = words.first()?;
        if is_in_path(program) {
            return Some(words);
        }
        self.entry.message = "Command not found";
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(text: &str) -> RunDialog {
        let mut dialog = RunDialog::new(EarlierCommands::default());
        for character in text.chars() {
            dialog.key(KeyPress {
                key: Keysym::from_char(character),
                character: Some(character),
            });
        }
        dialog
    }

    #[test]
    fn a_command_is_split_into_words() {
        assert_eq!(
            typed("sh -c \"a b\"").command(),
            Some(vec!["sh".into(), "-c".into(), "a b".into()])
        );
    }

    fn press(dialog: &mut RunDialog, key: Keysym) {
        dialog.key(KeyPress { key, character: None });
    }

    #[test]
    fn earlier_commands_come_back_from_the_last_to_the_first() {
        let mut earlier = EarlierCommands::default();
        for command in ["one", "two", "one"] {
            earlier.add(command);
        }
        let mut dialog = RunDialog::new(earlier);
        let mut shown = Vec::new();
        for key in [Keysym::Up, Keysym::Up, Keysym::Up, Keysym::Down, Keysym::Down] {
            press(&mut dialog, key);
            shown.push(dialog.entry.text.to_owned());
        }
        assert_eq!(shown, ["one", "two", "two", "one", ""]);
    }

    #[test]
    fn an_unknown_command_is_explained_until_the_next_key() {
        let mut dialog = typed("surely-not-installed");
        assert_eq!(dialog.command(), None);
        assert_eq!(dialog.entry.message, "Command not found");
        dialog.key(KeyPress {
            key: Keysym::BackSpace,
            character: None,
        });
        assert!(dialog.entry.message.is_empty());
        assert_eq!(typed("  ").command(), None);
    }
}
