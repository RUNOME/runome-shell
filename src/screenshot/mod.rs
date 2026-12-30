//! Pictures of the screen, a part of it or a window, for the user and for programs.

mod chooser;
mod saver;

use std::io;

use futures::channel::oneshot;
use rmutter::{Compositor, KeyPress, Keysym, MouseButton, Picture, Rectangle, ShareSource, Texture, WindowId};
use rtk::{Point, Rect};

pub use self::saver::{ColorParts, NOTIFICATION_ID, Saved, notification};
use self::{
    chooser::{Chooser, ChooserPicture, Pressed},
    saver::{Saver, color_at},
};
use crate::{
    layout::to_rect,
    painter::Painter,
    recording::{Part, Wish},
    scene::Scene,
    targets::Target,
};

const PROGRAM_HINT: &str = "A program asks for a picture";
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
    /// The windows in the order the chooser counts them.
    windows: Vec<WindowId>,
    /// The program that asks, or nothing when the user pressed a key.
    request: Option<PictureRequest>,
    /// Where the pointer was before the user went to the buttons.
    pointer: Point,
}

impl Question {
    fn hint(&self) -> Option<&'static str> {
        match self.request {
            None => None,
            Some(PictureRequest::Chosen(_) | PictureRequest::Screen(_)) => Some(PROGRAM_HINT),
            Some(PictureRequest::Color(_)) => Some(COLOR_HINT),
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
    /// The video the user asked for.
    video: Option<Wish>,
    /// What the user chose the last time.
    shows_pointer: bool,
}

/// Returns what the user wants a video of.
fn video_wish(compositor: &Compositor, question: &Question, shows_pointer: bool) -> Option<Wish> {
    let window = question
        .chooser
        .window()
        .and_then(|number| question.windows.get(number));
    if let Some(window) = window {
        return Some(Wish {
            source: ShareSource::Window(*window),
            part: None,
            shows_pointer,
        });
    }
    let place = question.chooser.screen();
    let screens = compositor.screens().into_iter();
    let screen = screens.into_iter().find(|screen| to_rect(screen.area) == place)?;
    let source = ShareSource::Screen(screen.name);
    let size_px = compositor.share_size_px(&source)?;
    let area = question.chooser.area();
    Some(Wish {
        source,
        part: area.map(|area| Part::new(area, place, size_px)),
        shows_pointer,
    })
}

fn take(compositor: &mut Compositor, position: Point, pointer: Option<Point>) {
    let place = |at: Point| (f64::from(at.x), f64::from(at.y)).into();
    compositor.take_picture(place(position), pointer.map(place));
}

impl Screenshots {
    pub fn new() -> Self {
        Self {
            question: None,
            question_picture: ChooserPicture::default(),
            purpose: None,
            saver: Saver::new(),
            video: None,
            shows_pointer: false,
        }
    }

    pub fn is_asking(&self) -> bool {
        self.question.is_some()
    }

    /// Returns what the question for a picture says.
    pub fn spoken(&self) -> Option<&'static str> {
        const KEYS: &str = "Choose what the picture shows. Enter takes it, Escape cancels.";
        self.question.as_ref().map(|question| question.hint().unwrap_or(KEYS))
    }

    /// Asks the user for a part of the screen.
    pub fn ask(&mut self, compositor: &Compositor, pointer: Point, is_video: bool) {
        self.open(compositor, None, pointer, Some(is_video));
    }

    /// Returns the video the user just asked for.
    pub fn take_video(&mut self) -> Option<Wish> {
        self.video.take()
    }

    fn open(
        &mut self,
        compositor: &Compositor,
        request: Option<PictureRequest>,
        pointer: Point,
        is_video: Option<bool>,
    ) {
        let screens = compositor.screens_for_shell();
        let desktop = screens.iter().copied().reduce(Rectangle::merge).unwrap_or_default();
        let windows = compositor.windows_in(desktop).rev();
        let (windows, places) = windows
            .map(|managed| (managed.id(), to_rect(compositor.place_of(managed))))
            .unzip();
        let screens = screens.into_iter().map(to_rect).collect();
        self.question = Some(Question {
            chooser: Chooser::new(screens, places, self.shows_pointer, is_video),
            windows,
            request,
            pointer,
        });
    }

    /// Takes a picture for the user, of an area or of the whole screen at the pointer.
    pub fn take_for_user(&mut self, compositor: &mut Compositor, area: Option<Rect>, pointer: Point) {
        self.purpose = Some(Purpose::ForUser(area));
        // The middle of a window decides which screen it is on.
        take(compositor, area.map_or(pointer, |area| area.center()), None);
    }

    /// Does what a program asks for, or asks the user first.
    pub fn answer(&mut self, compositor: &mut Compositor, request: PictureRequest, pointer: Point) {
        match request {
            PictureRequest::Screen(answer) => {
                self.purpose = Some(Purpose::ForProgram(None, answer));
                take(compositor, pointer, None);
            }
            PictureRequest::Chosen(_) | PictureRequest::Color(_) => self.open(compositor, Some(request), pointer, None),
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
            key => {
                if let Some(question) = &mut self.question {
                    question.chooser.key(key);
                }
            }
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
            (MouseButton::Left, true) => {
                if question.chooser.press(position) == Pressed::Shutter {
                    self.confirm(compositor);
                }
            }
            (MouseButton::Left, false) => question.chooser.release(),
            (_, true) => self.cancel(),
            (_, false) => {}
        }
    }

    fn pick_color(&mut self, compositor: &mut Compositor, position: Point) {
        let request = self.question.take().and_then(|question| question.request);
        if let Some(PictureRequest::Color(answer)) = request {
            self.purpose = Some(Purpose::Color(position, answer));
            take(compositor, position, None);
        }
    }

    /// Takes a picture of the chosen area, without the question itself.
    fn confirm(&mut self, compositor: &mut Compositor) {
        let Some(question) = self.question.take_if(|question| !question.is_for_color()) else {
            return;
        };
        let area = question.chooser.area();
        let screen = question.chooser.screen();
        self.shows_pointer = question.chooser.shows_pointer();
        if question.chooser.is_video() {
            self.video = video_wish(compositor, &question, self.shows_pointer);
            return;
        }
        let pointer = self.shows_pointer.then_some(question.pointer);
        self.purpose = Some(match question.request {
            Some(PictureRequest::Chosen(answer) | PictureRequest::Screen(answer)) => Purpose::ForProgram(area, answer),
            Some(PictureRequest::Color(_)) | None => Purpose::ForUser(area),
        });
        take(compositor, screen.center(), pointer);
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

    /// Paints the question on one screen, of which the main one starts at zero.
    pub fn paint(&mut self, screen: Rect, shade: &Texture, painter: &mut Painter, scene: &mut Scene) {
        if let Some(question) = &self.question {
            let is_main = screen.origin() == Point::default();
            if let Some(hint) = question.hint().filter(|_| is_main) {
                self.question_picture.paint_hint(hint, screen.size(), painter, scene);
            }
            // Shaded colors would be hard to pick.
            if !question.is_for_color() {
                self.question_picture
                    .paint(&question.chooser, screen, shade, painter, scene);
            }
            scene.target(screen, Target::Surface);
        }
    }
}
