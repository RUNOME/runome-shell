//! Asks whether a program may do something, such as use the camera.

use std::time::{Duration, Instant};

use futures::channel::oneshot;
use rmutter::Texture;
use rtk::{Align, Rect, Size, TextStyle, Weight};
use serde::{Deserialize, Serialize};
use zbus::{ObjectServer, OwnedObjectPath, Type, as_variant::optional};

use super::portal::{CANCELLED, CHOSEN, Reporter, SharingEvent, answered};
use crate::{
    dialog_parts::{self, BUTTON_HEIGHT, Buttons, PADDING, Spoken, TITLE_HEIGHT, draw_frame},
    notifications,
    painter::{Cached, Look, Painter, SMALL_TEXT_SIZE, TEXT_SIZE},
    scene::Scene,
    targets::Target,
};

/// A key or click that was meant for something else must not allow anything.
const TIME_TO_NOTICE: Duration = Duration::from_millis(500);
const LINE_SPACING: f32 = 8.0;
const SUBTITLE_HEIGHT: f32 = 44.0;
const SUBTITLE_LINES: usize = 2;
const BODY_HEIGHT: f32 = 60.0;
const BODY_LINES: usize = 3;
const SUBTITLE_TOP: f32 = PADDING + TITLE_HEIGHT + LINE_SPACING;
const BODY_TOP: f32 = SUBTITLE_TOP + SUBTITLE_HEIGHT + LINE_SPACING;
const SIZE: Size = Size::new(440.0, BODY_TOP + BODY_HEIGHT + LINE_SPACING + BUTTON_HEIGHT + PADDING);

/// What the question says.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Words {
    title: String,
    subtitle: String,
    body: String,
    deny: String,
    grant: String,
}

/// A program that waits for the permission of the user.
#[derive(Debug)]
pub struct AccessRequest {
    words: Words,
    pub answer: oneshot::Sender<bool>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Content {
    look: Look,
    words: Words,
    hovered: Option<Target>,
}

pub struct AccessQuestion {
    pub request: AccessRequest,
    opened: Instant,
}

impl AccessQuestion {
    pub fn new(request: AccessRequest) -> Self {
        Self {
            request,
            opened: Instant::now(),
        }
    }

    /// Returns what the question says.
    pub fn spoken(&self) -> Spoken {
        let words = &self.request.words;
        Spoken {
            cancel: words.deny.clone(),
            ..Spoken::new(&words.title, format!("{} {}", words.subtitle, words.body), &words.grant)
        }
    }

    /// Returns whether the user had time to read the question.
    pub fn is_noticed(&self) -> bool {
        self.opened.elapsed() >= TIME_TO_NOTICE
    }

    pub fn paint(
        &self,
        picture: &mut Cached<Content>,
        (screen, hovered): (Size, Option<Target>),
        shade: &Texture,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        let content = Content {
            look: painter.look,
            words: self.request.words.clone(),
            hovered: dialog_parts::hovered_button(hovered),
        };
        let texture = picture.get(content, |content| draw(content, painter));
        dialog_parts::place(&texture, SIZE, screen, shade, scene);
    }
}

fn draw(content: &Content, painter: &mut Painter) -> Texture {
    let palette = painter.palette();
    let words = &content.words;
    let buttons = Buttons {
        cancel: &words.deny,
        confirm: &words.grant,
        is_ready: true,
    };
    let mut canvas = draw_frame(SIZE, &words.title, buttons, content.hovered, painter);
    let width = SIZE.width - PADDING * 2.0;
    let normal = TextStyle::new(TEXT_SIZE, palette.text).align(Align::Center);
    let subtitle = Rect::new(PADDING, SUBTITLE_TOP, width, SUBTITLE_HEIGHT);
    let bold = normal.weight(Weight::Bold);
    painter
        .text
        .draw_paragraph(&mut canvas, &words.subtitle, subtitle, bold, SUBTITLE_LINES);
    let body = Rect::new(PADDING, BODY_TOP, width, BODY_HEIGHT);
    let small = TextStyle::new(SMALL_TEXT_SIZE, palette.dim_text).align(Align::Center);
    painter
        .text
        .draw_paragraph(&mut canvas, &words.body, body, small, BODY_LINES);
    Texture::new(&canvas)
}

#[derive(Debug, Default, Deserialize, Type)]
#[serde(default)]
#[zbus(signature = "a{sv}")]
struct AccessOptions {
    #[serde(with = "optional")]
    deny_label: Option<String>,
    #[serde(with = "optional")]
    grant_label: Option<String>,
}

#[derive(Debug, Default, Serialize, Type)]
#[zbus(signature = "a{sv}")]
struct AccessResults {}

/// Returns the label of a button without the marks for keys.
fn label(wanted: Option<String>, usual: &str) -> String {
    let label = wanted.unwrap_or_default().replace('_', "");
    if label.trim().is_empty() {
        usual.to_owned()
    } else {
        label
    }
}

pub(super) struct AccessPortal(pub Reporter);

#[zbus::interface(name = "org.freedesktop.impl.portal.Access")]
impl AccessPortal {
    #[allow(clippy::too_many_arguments, reason = "the portal defines them")]
    async fn access_dialog(
        &self,
        handle: OwnedObjectPath,
        _app_id: &str,
        _parent_window: &str,
        title: &str,
        subtitle: &str,
        body: &str,
        options: AccessOptions,
        #[zbus(object_server)] server: &ObjectServer,
    ) -> zbus::fdo::Result<(u32, AccessResults)> {
        let (answer, is_allowed) = oneshot::channel();
        let words = Words {
            title: notifications::limited(title),
            subtitle: notifications::limited(subtitle),
            body: notifications::limited(body),
            deny: label(options.deny_label, "Deny"),
            grant: label(options.grant_label, "Allow"),
        };
        self.0
            .report(SharingEvent::AccessAsked(AccessRequest { words, answer }));
        let is_allowed = answered(server, &handle, &self.0.wake, is_allowed).await?;
        let response = if is_allowed == Some(true) { CHOSEN } else { CANCELLED };
        Ok((response, AccessResults::default()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_always_have_a_name() {
        assert_eq!(label(None, "Deny"), "Deny");
        assert_eq!(label(Some("_".to_owned()), "Deny"), "Deny");
        assert_eq!(label(Some("_Turn On".to_owned()), "Allow"), "Turn On");
    }

    #[test]
    fn a_question_that_just_opened_cannot_be_allowed() {
        let words = Words {
            title: String::new(),
            subtitle: String::new(),
            body: String::new(),
            deny: String::new(),
            grant: String::new(),
        };
        let mut question = AccessQuestion::new(AccessRequest {
            words,
            answer: oneshot::channel().0,
        });
        assert!(!question.is_noticed());
        question.opened -= TIME_TO_NOTICE;
        assert!(question.is_noticed());
    }
}
