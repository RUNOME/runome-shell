//! Asks what to do with a program that does not answer.

use rmutter::{Texture, WindowId};
use rtk::Size;

use crate::{
    dialog_parts::{self, Buttons, Spoken, draw_message, hovered_button},
    painter::{Cached, Look, Painter},
    scene::Scene,
    targets::Target,
};

const SIZE: Size = Size::new(440.0, 196.0);
const WAIT: &str = "Wait";
const END: &str = "Force Quit";
const FIRST_LINE: &str = "You can give it more time, or end it now.";
const SECOND_LINE: &str = "Ending it loses what is not saved.";

/// What the picture of the dialog depends on.
type Content = (String, Look, Option<Target>);

pub struct StuckDialog {
    pub window: WindowId,
    title: String,
    picture: Cached<Content>,
}

impl StuckDialog {
    pub fn new(window: WindowId, name: &str) -> Self {
        Self {
            window,
            title: format!("{name} Does Not Respond"),
            picture: Cached::default(),
        }
    }

    /// Returns what the question says.
    pub fn spoken(&self) -> Spoken {
        Spoken {
            cancel: WAIT.to_owned(),
            ..Spoken::new(&self.title, format!("{FIRST_LINE} {SECOND_LINE}"), END)
        }
    }

    pub fn paint(
        &mut self,
        screen: Size,
        hovered: Option<Target>,
        shade: &Texture,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        let content = (self.title.clone(), painter.look, hovered_button(hovered));
        let buttons = Buttons {
            cancel: WAIT,
            ..Buttons::confirm(END)
        };
        let texture = self.picture.get(content, |(title, _, hovered)| {
            draw_message(SIZE, title, (FIRST_LINE, SECOND_LINE), buttons, *hovered, painter)
        });
        dialog_parts::place(&texture, SIZE, screen, shade, scene);
    }
}
