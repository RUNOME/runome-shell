//! Pictures of the screen, a part of it or a window, for the user and for programs.

mod chooser;
mod saver;

use std::io;

use futures::channel::oneshot;
use rmutter::{Compositor, KeyPress, Keysym, MouseButton, Picture, Texture};
use rtk::{Point, Rect, Size};

pub use self::saver::{ColorParts, Saved, notification};
use self::{
    chooser::{Chooser, ChooserPicture},
    saver::{Saver, color_at},
};
use crate::{painter::Painter, scene::Scene};

/// Where the main screen starts.
const MAIN_SCREEN: Point = Point::new(0.0, 0.0);
const HINT: &str = "Drag to choose an area, then press Enter. Esc cancels.";
const PROGRAM_HINT: &str = "A program asks for a picture. Drag to choose an area, then press Enter. Esc cancels.";
const COLOR_HINT: &str = "A program asks for a color. Click on it. Esc cancels.";

/// What a program waits for.
#[derive(Debug)]
pub enum PictureRequest {
    /// The address of a picture that the user chooses.
    Chosen(oneshot::Sender<String>),
    /// The address of a picture of the whole screen, which the user already allowed.
    Screen(oneshot::Sender<String>),
    Color(oneshot::Sender<ColorParts>),
}

impl PictureRequest {
    /// Returns whether the program no longer waits.
    pub fn is_over(&self) -> bool {
        match self {
            PictureRequest::Chosen(answer) | PictureRequest::Screen(answer) => answer.is_canceled(),
            PictureRequest::Color(answer) => answer.is_canceled(),
        }
    }
}

/// What happens to the picture that is being taken.
#[derive(Debug)]
enum Purpose {
    ForUser(Option<Rect>),
    ForProgram(Option<Rect>, oneshot::Sender<String>),
    Color(Point, oneshot::Sender<ColorParts>),
}

struct Question {
    chooser: Chooser,
    /// The program that asks, or nothing when the user pressed a key.
    request: Option<PictureRequest>,
}

impl Question {
    fn hint(&self) -> &'static str {
        match self.request {
            None => HINT,
            Some(PictureRequest::Chosen(_) | PictureRequest::Screen(_)) => PROGRAM_HINT,
            Some(PictureRequest::Color(_)) => COLOR_HINT,
        }
    }

    fn is_for_color(&self) -> bool {
        matches!(self.request, Some(PictureRequest::Color(_)))
    }
}

pub struct Screenshots {
    question: Option<Question>,
    question_picture: ChooserPicture,
    purpose: Option<Purpose>,
    saver: Saver,
}

fn take(compositor: &mut Compositor, position: Point) {
    compositor.take_picture((f64::from(position.x), f64::from(position.y)).into());
}

impl Screenshots {
    pub fn new() -> Self {
        Self {
            question: None,
            question_picture: ChooserPicture::default(),
            purpose: None,
            saver: Saver::new(),
        }
    }

    pub fn is_asking(&self) -> bool {
        self.question.is_some()
    }

    /// Asks the user for a part of the screen.
    pub fn ask(&mut self) {
        self.open(None);
    }

    fn open(&mut self, request: Option<PictureRequest>) {
        self.question = Some(Question {
            chooser: Chooser::default(),
            request,
        });
    }

    /// Takes a picture for the user, of an area or of the whole screen at the pointer.
    pub fn take_for_user(&mut self, compositor: &mut Compositor, area: Option<Rect>, pointer: Point) {
        self.purpose = Some(Purpose::ForUser(area));
        // The middle of a window decides which screen it is on.
        take(compositor, area.map_or(pointer, |area| area.center()));
    }

    /// Does what a program asks for, or asks the user first.
    pub fn answer(&mut self, compositor: &mut Compositor, request: PictureRequest, pointer: Point) {
        match request {
            PictureRequest::Screen(answer) => {
                self.purpose = Some(Purpose::ForProgram(None, answer));
                take(compositor, pointer);
            }
            PictureRequest::Chosen(_) | PictureRequest::Color(_) => self.open(Some(request)),
        }
    }

    /// Closes the question of a program that no longer waits.
    pub fn follow_programs(&mut self) {
        self.question
            .take_if(|question| question.request.as_ref().is_some_and(PictureRequest::is_over));
    }

    /// Forgets the question, which refuses what a program asked for.
    pub fn cancel(&mut self) {
        self.question = None;
    }

    pub fn key(&mut self, compositor: &mut Compositor, press: KeyPress) {
        match press.key {
            Keysym::Escape => self.cancel(),
            Keysym::Return | Keysym::KP_Enter | Keysym::space => self.confirm(compositor),
            _ => {}
        }
    }

    pub fn pointer_moved(&mut self, position: Point) {
        if let Some(question) = &mut self.question {
            question.chooser.drag(position);
        }
    }

    pub fn button(&mut self, compositor: &mut Compositor, position: Point, button: MouseButton, is_pressed: bool) {
        let Some(question) = &mut self.question else {
            return;
        };
        match (button, is_pressed) {
            (MouseButton::Left, false) if question.is_for_color() => self.pick_color(compositor, position),
            (MouseButton::Left, true) if question.is_for_color() => {}
            (MouseButton::Left, true) => question.chooser.press(position),
            (MouseButton::Left, false) => question.chooser.release(),
            (_, true) => self.cancel(),
            (_, false) => {}
        }
    }

    fn pick_color(&mut self, compositor: &mut Compositor, position: Point) {
        let request = self.question.take().and_then(|question| question.request);
        if let Some(PictureRequest::Color(answer)) = request {
            self.purpose = Some(Purpose::Color(position, answer));
            take(compositor, position);
        }
    }

    /// Takes a picture of the chosen area, without the question itself.
    fn confirm(&mut self, compositor: &mut Compositor) {
        let Some(question) = self.question.take_if(|question| !question.is_for_color()) else {
            return;
        };
        let area = question.chooser.area();
        self.purpose = Some(match question.request {
            Some(PictureRequest::Chosen(answer) | PictureRequest::Screen(answer)) => Purpose::ForProgram(area, answer),
            Some(PictureRequest::Color(_)) | None => Purpose::ForUser(area),
        });
        take(compositor, MAIN_SCREEN);
    }

    /// Uses the picture that was asked for, or refuses the program when there is none.
    pub fn taken(&mut self, compositor: &Compositor, picture: Option<Picture>) {
        let Some((purpose, picture)) = self.purpose.take().zip(picture) else {
            return;
        };
        match purpose {
            Purpose::ForUser(area) => self.saver.save(picture, area, compositor.waker()),
            Purpose::ForProgram(area, answer) => Saver::save_for(answer, picture, area),
            Purpose::Color(position, answer) => {
                if let Some(color) = color_at(&picture, position) {
                    // A program that no longer waits needs no color.
                    answer.send(color).unwrap_or_default();
                }
            }
        }
    }

    /// Returns a picture that was saved for the user.
    pub fn saved(&self) -> Option<io::Result<Saved>> {
        self.saver.result()
    }

    pub fn paint(&mut self, screen: Size, shade: &Texture, painter: &mut Painter, scene: &mut Scene) {
        if let Some(question) = &self.question {
            // Shaded colors would be hard to pick.
            let shade = (!question.is_for_color()).then_some(shade);
            let content = (&question.chooser, question.hint());
            self.question_picture.paint(content, screen, shade, painter, scene);
        }
    }
}
