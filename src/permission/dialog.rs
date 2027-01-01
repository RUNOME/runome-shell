//! The question for the password of an administrator.

use rmutter::{KeyPress, Texture};
use rtk::{Align, Point, Rect, Size, TextStyle, Weight};
use tracing::error;
use zeroize::Zeroizing;

use super::{
    Wake,
    agent::PermissionRequest,
    helper::{Helper, HelperMessage, HelperPlaces},
    login_rules,
};
use crate::{
    dialog_parts::{self, Buttons, PADDING, Spoken, SpokenField, TITLE_HEIGHT, draw_frame},
    notifications,
    painter::{Look, Painter, SMALL_TEXT_SIZE, TEXT_SIZE},
    prompt::{Entered, FIELD_SIZE, draw_field},
    targets::Target,
    typing,
};

const TITLE: &str = "Password Required";
pub const SIZE: Size = Size::new(440.0, 332.0);
const LINE_SPACING: f32 = 8.0;
const MESSAGE_HEIGHT: f32 = 66.0;
const MESSAGE_LINES: usize = 3;
const NAME_HEIGHT: f32 = 30.0;
const NOTE_HEIGHT: f32 = 24.0;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Stage {
    /// The helper starts or checks an answer.
    Waiting,
    Asking {
        hint: String,
        is_secret: bool,
    },
    /// The helper could not even ask.
    Failed,
}

pub struct PermissionDialog {
    request: PermissionRequest,
    places: HelperPlaces,
    wake: Wake,
    helper: Option<Helper>,
    /// Whether the dialog can ask for the password before the helper starts.
    is_password_only: bool,
    stage: Stage,
    typed: Zeroizing<String>,
    /// The password for a helper that has not asked for it yet.
    early_answer: Option<Zeroizing<String>>,
    note: String,
    has_answered: bool,
}

/// What the question looks like, without any secret.
#[derive(Clone, Debug, PartialEq)]
pub struct Content {
    look: Look,
    hovered: Option<Target>,
    message: String,
    account: String,
    entered: Entered,
    hint: String,
    note: String,
    confirm_name: &'static str,
}

#[cfg(test)]
impl Content {
    pub fn is_asking(&self, hint: &str) -> bool {
        self.hint == hint
    }

    pub fn note(&self) -> &str {
        &self.note
    }
}

impl PermissionDialog {
    pub fn new(request: PermissionRequest, places: HelperPlaces, wake: Wake) -> Self {
        let mut dialog = Self {
            is_password_only: login_rules::want_only_a_password(&places.rules),
            request,
            places,
            wake,
            helper: None,
            stage: Stage::Waiting,
            typed: typing::empty_text(),
            early_answer: None,
            note: String::new(),
            has_answered: false,
        };
        dialog.ask();
        dialog
    }

    pub fn is_for(&self, cookie: &str) -> bool {
        self.request.cookie == cookie
    }

    #[cfg(test)]
    pub fn has_helper(&self) -> bool {
        self.helper.is_some()
    }

    /// Asks for the password, or lets the helper ask for what it wants.
    fn ask(&mut self) {
        if !self.is_password_only {
            self.start_helper();
            return;
        }
        // A helper that gets no answer counts as a wrong password, and a few of them lock the account.
        self.helper = None;
        self.stage = Stage::Asking {
            hint: "Password".to_owned(),
            is_secret: true,
        };
    }

    fn start_helper(&mut self) {
        self.has_answered = false;
        self.stage = Stage::Waiting;
        let request = &self.request;
        match Helper::start(&self.places, &request.account, &request.cookie, self.wake.clone()) {
            Ok(helper) => self.helper = Some(helper),
            Err(error) => {
                error!(%error, "Could not start the password helper");
                self.fail();
            }
        }
    }

    fn fail(&mut self) {
        self.helper = None;
        self.early_answer = None;
        self.stage = Stage::Failed;
        self.typed = typing::empty_text();
        if self.note.is_empty() {
            "The password cannot be checked.".clone_into(&mut self.note);
        }
    }

    /// Reacts to the helper and returns whether the password was right.
    pub fn follow(&mut self) -> bool {
        while let Some(message) = self.helper.as_ref().and_then(Helper::message) {
            match message {
                HelperMessage::Question { is_secret: true, .. } if self.early_answer.is_some() => {
                    self.typed = self.early_answer.take().unwrap_or_else(typing::empty_text);
                    self.answer();
                }
                HelperMessage::Question { text, is_secret } => {
                    let hint = text.trim_end_matches([':', ' ']).to_owned();
                    self.stage = Stage::Asking { hint, is_secret };
                }
                HelperMessage::Note(text) => self.note = notifications::limited(&text),
                HelperMessage::Finished { is_right: true } => return true,
                // Without an answer the next attempt would fail the same way, over and over.
                HelperMessage::Finished { is_right: false } if !self.has_answered => self.fail(),
                HelperMessage::Finished { is_right: false } => {
                    if self.note.is_empty() {
                        "That did not work. Try again.".clone_into(&mut self.note);
                    }
                    self.ask();
                }
            }
        }
        false
    }

    pub fn key(&mut self, press: KeyPress) {
        if matches!(self.stage, Stage::Asking { .. }) {
            typing::edit(&mut self.typed, press);
        }
    }

    pub fn confirm(&mut self) {
        match self.stage {
            Stage::Waiting => {}
            Stage::Failed => {
                self.note.clear();
                self.ask();
            }
            Stage::Asking { .. } if self.helper.is_none() => {
                self.note.clear();
                self.early_answer = Some(typing::take(&mut self.typed));
                self.start_helper();
            }
            Stage::Asking { .. } => {
                self.note.clear();
                self.answer();
            }
        }
    }

    fn answer(&mut self) {
        let Some(helper) = &mut self.helper else {
            return;
        };
        self.stage = Stage::Waiting;
        self.has_answered = true;
        if let Err(error) = helper.answer(&typing::take(&mut self.typed)) {
            error!(%error, "Could not hand over the password");
            self.fail();
        }
    }

    pub fn forget_typed(&mut self) {
        self.typed = typing::empty_text();
    }

    /// Closes the question and lets the program know.
    pub fn finish(self, is_allowed: bool) {
        // The helper has to end first, so no late answer reaches polkit.
        drop(self.helper);
        self.request.finish(is_allowed);
    }

    /// Returns what the question says, without the secret.
    pub fn spoken(&self, look: Look, is_caps_lock_on: bool) -> Spoken {
        let content = self.content(look, None, is_caps_lock_on);
        Spoken {
            field: Some(SpokenField {
                name: content.hint,
                entered: content.entered,
            }),
            note: content.note,
            ..Spoken::new(TITLE, content.message, content.confirm_name)
        }
    }

    pub fn content(&self, look: Look, hovered: Option<Target>, is_caps_lock_on: bool) -> Content {
        let (hint, is_secret) = match &self.stage {
            Stage::Waiting => ("Checking…", true),
            Stage::Failed => ("", true),
            Stage::Asking { hint, is_secret } => (hint.as_str(), *is_secret),
        };
        let entered = if is_secret {
            Entered::Dots(self.typed.chars().count())
        } else {
            Entered::Text(self.typed.to_string())
        };
        let note = if self.note.is_empty() && is_caps_lock_on {
            "Caps Lock is on".to_owned()
        } else {
            self.note.clone()
        };
        Content {
            look,
            hovered: dialog_parts::hovered_button(hovered),
            message: notifications::limited(&self.request.message),
            account: self.request.account.clone(),
            entered,
            hint: hint.to_owned(),
            note,
            confirm_name: if self.stage == Stage::Failed {
                "Try Again"
            } else {
                "Allow"
            },
        }
    }
}

pub fn draw(content: &Content, painter: &mut Painter) -> Texture {
    let palette = painter.palette();
    let mut canvas = draw_frame(
        SIZE,
        TITLE,
        Buttons::confirm(content.confirm_name),
        content.hovered,
        painter,
    );
    let width = SIZE.width - PADDING * 2.0;
    let normal = TextStyle::new(TEXT_SIZE, palette.text).align(Align::Center);
    let message_rect = Rect::new(PADDING, PADDING + TITLE_HEIGHT + LINE_SPACING, width, MESSAGE_HEIGHT);
    painter
        .text
        .draw_paragraph(&mut canvas, &content.message, message_rect, normal, MESSAGE_LINES);
    let name_rect = Rect::new(PADDING, message_rect.bottom(), width, NAME_HEIGHT);
    let bold = normal.weight(Weight::Bold);
    painter.text.draw(&mut canvas, &content.account, name_rect, bold);
    let field_y = name_rect.bottom() + LINE_SPACING / 2.0 + FIELD_SIZE.height / 2.0;
    let field = Rect::centered_at(Point::new(SIZE.width / 2.0, field_y), FIELD_SIZE);
    draw_field(&mut canvas, painter, field, &content.entered, &content.hint, palette);
    let note_rect = Rect::new(PADDING, field.bottom() + LINE_SPACING, width, NOTE_HEIGHT);
    let small = TextStyle::new(SMALL_TEXT_SIZE, palette.text).align(Align::Center);
    painter.text.draw(&mut canvas, &content.note, note_rect, small);
    Texture::new(&canvas)
}
