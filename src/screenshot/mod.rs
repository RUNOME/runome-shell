//! Pictures of the screen, a part of it or a window, for the user and for programs.

mod chooser;
mod saver;
pub mod symbols;
mod view;

use std::{
    collections::VecDeque,
    io,
    time::{Duration, Instant},
};

use futures::channel::oneshot;
use rmutter::{
    Compositor, CursorIcon, KeyPress, Keysym, MouseButton, Picture, Rectangle, ShareSource, Texture, WindowId,
};
use rtk::{Point, Rect};

pub use self::saver::{ColorParts, NOTIFICATION_ID, Saved, notification};
use self::{
    chooser::{Choice, Chooser, Pressed, Remembered},
    saver::{Saver, color_at},
    view::{Behind, View},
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

/// What a picture that is being taken is for.
#[derive(Debug)]
enum Purpose {
    User,
    Program(oneshot::Sender<String>),
    /// The screens as they are when a question opens.
    Question,
}

/// A question that opens as soon as the pictures of all screens are there.
struct Opening {
    /// The program that asks, or nothing when the user pressed a key.
    request: Option<PictureRequest>,
    /// Whether the user wants a video, or nothing when only a picture is possible.
    is_video: Option<bool>,
    pointer: Point,
    pictures: Vec<Picture>,
    missing: usize,
}

/// A screen as it was when the question opened.
struct Frozen {
    picture: Picture,
    texture: Texture,
}

impl Frozen {
    fn is_of(&self, screen: Rect) -> bool {
        to_rect(self.picture.area) == screen
    }
}

struct Question {
    chooser: Chooser,
    view: View,
    /// The windows in the order the chooser counts them.
    windows: Vec<WindowId>,
    request: Option<PictureRequest>,
    /// Where the pointer was before the user went to the buttons.
    pointer: Point,
    screens: Vec<Frozen>,
    /// The screen that the pointer was on, together with the pointer.
    with_pointer: Option<Frozen>,
}

impl Question {
    fn reason(&self) -> Option<&'static str> {
        match self.request {
            None => None,
            Some(PictureRequest::Chosen(_) | PictureRequest::Screen(_)) => Some(PROGRAM_HINT),
            Some(PictureRequest::Color(_)) => Some(COLOR_HINT),
        }
    }

    fn is_for_color(&self) -> bool {
        matches!(self.request, Some(PictureRequest::Color(_)))
    }

    fn frozen(&self, screen: Rect) -> Option<&Frozen> {
        let with_pointer = self.with_pointer.as_ref();
        let with_pointer = with_pointer.filter(|frozen| self.chooser.shows_pointer() && frozen.is_of(screen));
        with_pointer.or_else(|| self.screens.iter().find(|frozen| frozen.is_of(screen)))
    }
}

pub struct Screenshots {
    question: Option<Question>,
    opening: Option<Opening>,
    /// A question that was answered and fades away.
    leaving: Option<Question>,
    /// What the pictures that were asked for are for, in the same order.
    wanted: VecDeque<Purpose>,
    saver: Saver,
    /// The video the user asked for.
    video: Option<Wish>,
    /// What the user chose the last time.
    last: Remembered,
}

/// Returns what the user wants a video of.
fn video_wish(compositor: &Compositor, question: &Question) -> Option<Wish> {
    let shows_pointer = question.chooser.shows_pointer();
    let (place, area) = match question.chooser.choice() {
        Choice::Window(number) => {
            return Some(Wish {
                source: ShareSource::Window(*question.windows.get(number)?),
                part: None,
                shows_pointer,
            });
        }
        Choice::Screen(screen) => (screen, None),
        Choice::Area { screen, area } => (screen, Some(area)),
    };
    let screens = compositor.screens().into_iter();
    let screen = screens.into_iter().find(|screen| to_rect(screen.area) == place)?;
    let source = ShareSource::Screen(screen.name);
    let size_px = compositor.share_size_px(&source)?;
    Some(Wish {
        source,
        part: area.map(|area| Part::new(area, place, size_px)),
        shows_pointer,
    })
}

fn position(at: Point) -> rmutter::Point<f64, rmutter::Logical> {
    (f64::from(at.x), f64::from(at.y)).into()
}

impl Screenshots {
    pub fn new() -> Self {
        Self {
            question: None,
            opening: None,
            leaving: None,
            wanted: VecDeque::new(),
            saver: Saver::new(),
            video: None,
            last: Remembered::default(),
        }
    }

    pub fn is_asking(&self) -> bool {
        self.question.is_some() || self.opening.is_some()
    }

    pub fn is_animating(&self, now: Instant) -> bool {
        let questions = self.question.iter().chain(&self.leaving);
        questions.into_iter().any(|question| question.view.is_animating(now))
    }

    /// Returns how long it takes until something else appears on its own.
    pub fn until_change(&self, now: Instant) -> Option<Duration> {
        self.question.as_ref()?.chooser.until_hint(now)
    }

    pub fn pointer_shape(&self) -> CursorIcon {
        match &self.question {
            Some(question) if question.is_for_color() => CursorIcon::Crosshair,
            Some(question) => question.chooser.pointer_shape(),
            None => CursorIcon::Default,
        }
    }

    /// Returns what the question for a picture says.
    pub fn spoken(&self) -> Option<&'static str> {
        const KEYS: &str = "Choose what the picture shows. Enter takes it, Escape cancels.";
        self.question.as_ref().map(|question| question.reason().unwrap_or(KEYS))
    }

    /// Asks the user for a part of the screen.
    pub fn ask(&mut self, compositor: &mut Compositor, pointer: Point, is_video: bool) {
        self.begin(compositor, None, pointer, Some(is_video));
    }

    /// Returns the video the user just asked for.
    pub fn take_video(&mut self) -> Option<Wish> {
        self.video.take()
    }

    /// Takes pictures of all screens, which the question then shows instead of what moves on behind it.
    fn begin(
        &mut self,
        compositor: &mut Compositor,
        request: Option<PictureRequest>,
        pointer: Point,
        is_video: Option<bool>,
    ) {
        if self.is_asking() {
            return;
        }
        // What fades away must not be on the pictures.
        self.leaving = None;
        let screens = compositor.screens_for_shell();
        for screen in &screens {
            compositor.take_picture(position(to_rect(*screen).center()), None);
        }
        compositor.take_picture(position(pointer), Some(position(pointer)));
        let missing = screens.len() + 1;
        self.wanted.extend((0..missing).map(|_| Purpose::Question));
        self.opening = Some(Opening {
            request,
            is_video,
            pointer,
            pictures: Vec::new(),
            missing,
        });
    }

    /// Opens the question once all screens are frozen.
    fn open(&mut self, compositor: &mut Compositor) {
        let Some(opening) = self.opening.take() else {
            return;
        };
        let freeze = |picture: Picture| Frozen {
            texture: Texture::from_picture(&picture),
            picture,
        };
        let mut frozen: Vec<Frozen> = opening.pictures.into_iter().map(freeze).collect();
        let screens = compositor.screens_for_shell();
        if frozen.len() <= screens.len() {
            self.saver.refuse("The screen cannot be read.", compositor.waker());
            return;
        }
        // The picture with the pointer was taken last.
        let with_pointer = frozen.pop();
        let desktop = screens.iter().copied().reduce(Rectangle::merge).unwrap_or_default();
        let windows = compositor.windows_in(desktop).rev();
        let (windows, places): (Vec<_>, Vec<_>) = windows
            .map(|managed| (managed.id(), to_rect(compositor.place_of(managed))))
            .unzip();
        let screens = screens.into_iter().map(to_rect).collect();
        // The menu of a program would keep the pointer for itself, and is on the pictures already.
        compositor.close_program_menu();
        self.question = Some(Question {
            chooser: Chooser::new(screens, &places, self.last, opening.is_video),
            view: View::new(),
            windows,
            request: opening.request,
            pointer: opening.pointer,
            screens: frozen,
            with_pointer,
        });
    }

    /// Takes a picture of the whole screen at the pointer for the user.
    pub fn take_screen(&mut self, compositor: &mut Compositor, pointer: Point) {
        self.wanted.push_back(Purpose::User);
        compositor.take_picture(position(pointer), None);
    }

    /// Takes a picture of a window for the user.
    pub fn take_window(&mut self, compositor: &mut Compositor, window: WindowId) {
        self.wanted.push_back(Purpose::User);
        compositor.take_window_picture(window, None);
    }

    /// Does what a program asks for, or asks the user first.
    pub fn answer(&mut self, compositor: &mut Compositor, request: PictureRequest, pointer: Point) {
        match request {
            PictureRequest::Screen(answer) => {
                self.wanted.push_back(Purpose::Program(answer));
                compositor.take_picture(position(pointer), None);
            }
            PictureRequest::Chosen(_) | PictureRequest::Color(_) => {
                self.begin(compositor, Some(request), pointer, None);
            }
        }
    }

    /// Closes the question of a program that no longer waits.
    pub fn follow_programs(&mut self) {
        let request = self.question.as_ref().and_then(|question| question.request.as_ref());
        if request.is_some_and(PictureRequest::is_over) {
            self.cancel();
        }
    }

    /// Forgets the question, which refuses what a program asked for.
    pub fn cancel(&mut self) {
        if let Some(question) = self.question.take() {
            self.last = question.chooser.remembered();
            self.fade(question);
        }
    }

    fn fade(&mut self, mut question: Question) {
        question.view.disappear(Instant::now());
        question.request = None;
        self.leaving = Some(question);
    }

    pub fn key(&mut self, compositor: &mut Compositor, press: KeyPress) {
        /// What Ctrl and C type together.
        const COPY: char = '\u{3}';
        match press.key {
            Keysym::Escape => self.cancel(),
            Keysym::Return | Keysym::KP_Enter | Keysym::space => self.confirm(compositor),
            _ if press.character == Some(COPY) => self.confirm(compositor),
            key => {
                if let Some(question) = &mut self.question {
                    question.chooser.key(key);
                }
            }
        }
    }

    pub fn pointer_moved(&mut self, position: Point) {
        if let Some(question) = &mut self.question {
            let now = Instant::now();
            question.chooser.point_at(position, now);
            question.view.follow(question.chooser.is_dragging(), now);
        }
    }

    pub fn button(&mut self, compositor: &mut Compositor, position: Point, button: MouseButton, is_pressed: bool) {
        let Some(question) = &mut self.question else {
            return;
        };
        let now = Instant::now();
        match (button, is_pressed) {
            (MouseButton::Left, false) if question.is_for_color() => self.pick_color(position),
            (MouseButton::Left, true) if question.is_for_color() => {}
            (MouseButton::Left, true) => match question.chooser.press(position, now) {
                Pressed::Shutter => self.confirm(compositor),
                Pressed::Close => self.cancel(),
                Pressed::Nothing => {}
            },
            (MouseButton::Left, false) => {
                question.chooser.release();
                question.view.follow(false, now);
            }
            (_, true) => self.cancel(),
            (_, false) => {}
        }
    }

    fn pick_color(&mut self, position: Point) {
        let Some(mut question) = self.question.take() else {
            return;
        };
        let mut pictures = question.screens.iter().map(|frozen| &frozen.picture);
        let color = pictures.find_map(|picture| color_at(picture, position));
        if let (Some(PictureRequest::Color(answer)), Some(color)) = (question.request.take(), color) {
            // A program that no longer waits needs no color.
            answer.send(color).unwrap_or_default();
        }
        self.fade(question);
    }

    /// Uses what the user chose.
    fn confirm(&mut self, compositor: &mut Compositor) {
        let Some(mut question) = self.question.take_if(|question| !question.is_for_color()) else {
            return;
        };
        self.last = question.chooser.remembered();
        if question.chooser.is_video() == Some(true) {
            // The question disappears at once, because it would be on the first pictures.
            self.video = video_wish(compositor, &question);
            return;
        }
        let answer = match question.request.take() {
            Some(PictureRequest::Chosen(answer) | PictureRequest::Screen(answer)) => Some(answer),
            Some(PictureRequest::Color(_)) | None => None,
        };
        let (screen, area) = match question.chooser.choice() {
            Choice::Area { screen, area } => (screen, Some(area)),
            Choice::Screen(screen) => (screen, None),
            Choice::Window(number) => {
                if let Some(window) = question.windows.get(number) {
                    let pointer = question.chooser.shows_pointer().then(|| position(question.pointer));
                    self.wanted.push_back(answer.map_or(Purpose::User, Purpose::Program));
                    compositor.take_window_picture(*window, pointer);
                }
                self.fade(question);
                return;
            }
        };
        if let Some(frozen) = question.frozen(screen) {
            let picture = frozen.picture.clone();
            match answer {
                Some(answer) => Saver::save_for(answer, picture, area),
                None => self.saver.save(picture, area, compositor.waker()),
            }
        }
        self.fade(question);
    }

    /// Uses the oldest picture that was asked for, or refuses the program when there is none.
    pub fn taken(&mut self, compositor: &mut Compositor, picture: Option<Picture>) {
        match (self.wanted.pop_front(), picture) {
            (Some(Purpose::Question), picture) => {
                let Some(opening) = &mut self.opening else {
                    return;
                };
                opening.pictures.extend(picture);
                opening.missing -= 1;
                if opening.missing == 0 {
                    self.open(compositor);
                }
            }
            (Some(Purpose::User), Some(picture)) => self.saver.save(picture, None, compositor.waker()),
            (Some(Purpose::User), None) => {
                self.saver.refuse("The screen cannot be read.", compositor.waker());
            }
            (Some(Purpose::Program(answer)), Some(picture)) => Saver::save_for(answer, picture, None),
            (Some(Purpose::Program(_)) | None, _) => {}
        }
    }

    /// Returns a picture that was saved for the user.
    pub fn saved(&self) -> Option<io::Result<Saved>> {
        self.saver.result()
    }

    /// Paints the question on one screen, of which the main one starts at zero.
    pub fn paint(
        &mut self,
        (screen, now): (Rect, Instant),
        shade: &Texture,
        backdrop: &Texture,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        self.leaving.take_if(|question| question.view.is_gone(now));
        if self.question.is_some() {
            scene.target(screen, Target::Surface);
        }
        let Some(question) = self.question.as_mut().or(self.leaving.as_mut()) else {
            return;
        };
        let is_main = screen == question.chooser.main_screen();
        if let Some(reason) = question.reason().filter(|_| is_main) {
            question.view.paint_reason(reason, screen, painter, scene);
        }
        // A video shows what moves, so the question for one does too.
        let is_live = question.chooser.is_video() == Some(true);
        let frozen = question.frozen(screen).filter(|_| !is_live);
        let frozen = frozen.map(|frozen| frozen.texture.clone());
        // Shaded colors would be hard to pick.
        if question.is_for_color() {
            if let Some(frozen) = &frozen {
                scene.picture(frozen, screen, 1.0);
            }
            return;
        }
        let behind = Behind {
            shade,
            backdrop,
            frozen: frozen.as_ref(),
        };
        let Question {
            chooser, view, windows, ..
        } = question;
        view.paint(chooser, (screen, now), windows, &behind, painter, scene);
    }
}
