//! Asks before the user leaves, because programs lose what is not saved.

use rmutter::Texture;
use rtk::Size;

use crate::{
    dialog_parts::{self, Buttons, Spoken, draw_message, hovered_button},
    painter::{Cached, Look, Painter},
    scene::Scene,
    session::{Ending, Refusal},
    targets::Target,
};

const SIZE: Size = Size::new(440.0, 196.0);

#[derive(Clone, Debug, PartialEq)]
enum Stage {
    Asking,
    /// The session was asked to end and did not answer yet.
    Waiting,
    Refused(Refusal),
}

/// Who loses something when the computer turns off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Affected {
    /// The user of this desktop.
    User,
    /// Somebody else who is logged in.
    Others,
    Nobody,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EndDialog {
    ending: Ending,
    stage: Stage,
    affected: Affected,
}

/// What a dialog looks like, to know when to draw it again.
#[derive(Clone, Debug, PartialEq)]
struct Content {
    dialog: EndDialog,
    look: Look,
    hovered: Option<Target>,
}

#[derive(Default)]
pub struct EndDialogPicture {
    dialog: Cached<Content>,
}

impl EndDialog {
    pub fn new(ending: Ending) -> Self {
        Self {
            ending,
            stage: Stage::Asking,
            affected: Affected::User,
        }
    }

    /// Asks on the login screen, where desktops of others may still run.
    pub fn at_login(ending: Ending, has_sessions: bool) -> Self {
        let affected = if has_sessions {
            Affected::Others
        } else {
            Affected::Nobody
        };
        Self {
            affected,
            ..Self::new(ending)
        }
    }

    /// Returns what to ask the session for, unless it is still busy with the last request.
    pub fn confirm(&mut self) -> Option<(Ending, bool)> {
        let is_forced = match &self.stage {
            Stage::Waiting => return None,
            Stage::Asking | Stage::Refused(Refusal::Failed(_)) => false,
            Stage::Refused(Refusal::Busy(_)) => true,
        };
        self.stage = Stage::Waiting;
        Some((self.ending, is_forced))
    }

    pub fn refused(&mut self, refusal: Refusal) {
        self.stage = Stage::Refused(refusal);
    }

    /// Returns two lines that explain what happens.
    fn message(&self) -> (String, String) {
        match &self.stage {
            Stage::Asking | Stage::Waiting => self.warning(),
            Stage::Refused(Refusal::Busy(reason)) => match reason.split_once(": ") {
                Some((program, why)) => (program.to_owned(), why.to_owned()),
                None => (reason.clone(), String::new()),
            },
            Stage::Refused(Refusal::Failed(reason)) => ("That did not work.".to_owned(), reason.clone()),
        }
    }

    fn warning(&self) -> (String, String) {
        let (first, second) = match (self.affected, self.ending) {
            (Affected::User, _) => ("All programs will be closed.", "Save your work before you continue."),
            (Affected::Others, _) => ("Somebody else is still logged in.", "Their programs will be closed."),
            (Affected::Nobody, Ending::Restart) => ("The computer will restart.", ""),
            (Affected::Nobody, _) => ("The computer will turn off.", ""),
        };
        (first.to_owned(), second.to_owned())
    }

    /// Returns what the question says.
    pub fn spoken(&self) -> Spoken {
        let (first, second) = self.message();
        Spoken::new(self.ending.name(), format!("{first} {second}"), &self.confirm_name())
    }

    fn confirm_name(&self) -> String {
        match self.stage {
            Stage::Refused(Refusal::Busy(_)) => format!("{} Anyway", self.ending.name()),
            Stage::Refused(Refusal::Failed(_)) => "Try Again".to_owned(),
            Stage::Asking | Stage::Waiting => self.ending.name().to_owned(),
        }
    }
}

fn draw(content: &Content, painter: &mut Painter) -> Texture {
    let dialog = &content.dialog;
    let (first, second) = dialog.message();
    let confirm = dialog.confirm_name();
    let buttons = Buttons::confirm(&confirm);
    let title = dialog.ending.name();
    draw_message(SIZE, title, (&first, &second), buttons, content.hovered, painter)
}

impl EndDialogPicture {
    pub fn paint(
        &mut self,
        dialog: &EndDialog,
        screen: Size,
        hovered: Option<Target>,
        shade: &Texture,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        let content = Content {
            dialog: dialog.clone(),
            look: painter.look,
            hovered: hovered_button(hovered),
        };
        let texture = self.dialog.get(content, |content| draw(content, painter));
        dialog_parts::place(&texture, SIZE, screen, shade, scene);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_busy_program_makes_the_next_request_forced() {
        let mut dialog = EndDialog::new(Ending::Restart);
        assert_eq!(dialog.confirm(), Some((Ending::Restart, false)));
        assert_eq!(dialog.confirm(), None, "a second click changes nothing");
        dialog.refused(Refusal::Failed("no answer".to_owned()));
        assert_eq!(dialog.confirm(), Some((Ending::Restart, false)));
        dialog.refused(Refusal::Busy("Files is busy: copying".to_owned()));
        assert_eq!(dialog.message(), ("Files is busy".to_owned(), "copying".to_owned()));
        assert_eq!(dialog.confirm(), Some((Ending::Restart, true)));
    }
}
