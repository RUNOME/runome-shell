//! The question which part of the screen a picture shows.

use rmutter::{Keysym, Texture};
use rtk::{Align, Color, Point, Rect, Size, TextStyle};

use crate::{
    painter::{Cached, Look, Painter, TEXT_SIZE},
    scene::Scene,
};

/// A smaller area counts as a click that chooses nothing.
const SMALLEST_AREA: f32 = 8.0;
const BORDER_WIDTH: f32 = 2.0;
const SHADE_OPACITY: f32 = 0.5;
/// How much of the screen the first area covers.
const FIRST_AREA_SHARE: f32 = 0.5;
/// How far from a corner of the area the pointer can take it.
const CORNER_REACH: f32 = 14.0;
const HANDLE_RADIUS: f32 = 7.0;

const HINT_SIZE: Size = Size::new(400.0, 44.0);
const HINT_GAP: f32 = 12.0;
const BAR_SIZE: Size = Size::new(528.0, 84.0);
const BAR_BOTTOM: f32 = 48.0;
const BAR_PADDING: f32 = 10.0;
const BAR_RADIUS: f32 = 22.0;
const TILE_WIDTH: f32 = 88.0;
const TILE_GAP: f32 = 4.0;
const SYMBOL_SIZE: f32 = 24.0;

/// What the picture shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum Mode {
    #[default]
    Area,
    Screen,
    Window,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BarButton {
    Mode(Mode),
    /// Whether a video is recorded instead of taking a picture.
    Video,
    Pointer,
    Shutter,
}

impl BarButton {
    const ALL: [BarButton; 6] = [
        BarButton::Mode(Mode::Area),
        BarButton::Mode(Mode::Screen),
        BarButton::Mode(Mode::Window),
        BarButton::Video,
        BarButton::Pointer,
        BarButton::Shutter,
    ];

    fn face(self) -> (&'static str, &'static str) {
        match self {
            BarButton::Mode(Mode::Area) => ("Selection", "edit-select-all-symbolic"),
            BarButton::Mode(Mode::Screen) => ("Screen", "video-display-symbolic"),
            BarButton::Mode(Mode::Window) => ("Window", "focus-windows-symbolic"),
            BarButton::Video => ("Video", "camera-video-symbolic"),
            BarButton::Pointer => ("Pointer", "input-mouse-symbolic"),
            BarButton::Shutter => ("Capture", "camera-photo-symbolic"),
        }
    }

    /// Returns where the button is in the bar.
    fn place(self) -> Rect {
        let index = BarButton::ALL
            .iter()
            .position(|button| *button == self)
            .unwrap_or_default();
        let x = BAR_PADDING + index as f32 * (TILE_WIDTH - TILE_GAP);
        Rect::new(
            x,
            BAR_PADDING,
            TILE_WIDTH - TILE_GAP * 2.0,
            BAR_SIZE.height - BAR_PADDING * 2.0,
        )
    }
}

/// What a press of the button did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pressed {
    Nothing,
    /// The user wants the picture now.
    Shutter,
}

/// What the pointer changes while the button is held.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Grab {
    /// Draws the area from this corner to the pointer.
    From(Point),
    /// Moves the area, whose corner was this far from the pointer.
    Move(Point),
}

/// The question which part of the screen the user wants.
#[derive(Debug)]
pub struct Chooser {
    /// Every screen, starting with the main one.
    screens: Vec<Rect>,
    /// The screen the picture is of, unless a window decides it.
    screen: Rect,
    mode: Mode,
    grab: Option<Grab>,
    area: Rect,
    /// Where the windows in view are, the front one first.
    windows: Vec<Rect>,
    chosen_window: usize,
    shows_pointer: bool,
    /// Whether the user wants a video, or nothing when only a picture is possible.
    is_video: Option<bool>,
}

/// What the bar with the buttons shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct BarLook {
    mode: Mode,
    is_video: Option<bool>,
    shows_pointer: bool,
    has_windows: bool,
}

fn bar_place(screen: Rect) -> Rect {
    let x = ((screen.width - BAR_SIZE.width) / 2.0).round();
    Rect::new(
        screen.x + x,
        screen.bottom() - BAR_BOTTOM - BAR_SIZE.height,
        BAR_SIZE.width,
        BAR_SIZE.height,
    )
}

fn corners(area: Rect) -> [Point; 4] {
    [
        Point::new(area.x, area.y),
        Point::new(area.right(), area.y),
        Point::new(area.x, area.bottom()),
        Point::new(area.right(), area.bottom()),
    ]
}

impl Chooser {
    /// Starts on the main screen, which is the first one.
    pub fn new(screens: Vec<Rect>, windows: Vec<Rect>, shows_pointer: bool, is_video: Option<bool>) -> Self {
        let screen = screens.first().copied().unwrap_or_default();
        let (width, height) = (screen.width * FIRST_AREA_SHARE, screen.height * FIRST_AREA_SHARE);
        let (x, y) = ((screen.width - width) / 2.0, (screen.height - height) / 2.0);
        Self {
            screens,
            screen,
            mode: Mode::default(),
            grab: None,
            area: Rect::new(x.round(), y.round(), width.round(), height.round()),
            windows,
            chosen_window: 0,
            shows_pointer,
            is_video,
        }
    }

    pub fn shows_pointer(&self) -> bool {
        self.shows_pointer
    }

    pub fn is_video(&self) -> bool {
        self.is_video == Some(true)
    }

    /// Returns the number of the chosen window when the picture shows only that.
    pub fn window(&self) -> Option<usize> {
        (self.mode == Mode::Window).then_some(self.chosen_window)
    }

    fn toggle_video(&mut self) {
        self.is_video = self.is_video.map(|is_video| !is_video);
    }

    /// Returns the chosen area, or nothing for the whole screen.
    pub fn area(&self) -> Option<Rect> {
        match self.mode {
            Mode::Area => Some(self.area),
            Mode::Screen => None,
            Mode::Window => self.windows.get(self.chosen_window).copied(),
        }
    }

    /// Returns the screen that the picture is taken of.
    pub fn screen(&self) -> Rect {
        let window = self
            .windows
            .get(self.chosen_window)
            .filter(|_| self.mode == Mode::Window);
        window
            .and_then(|window| self.screen_at(window.center()))
            .unwrap_or(self.screen)
    }

    fn screen_at(&self, position: Point) -> Option<Rect> {
        self.screens.iter().copied().find(|screen| screen.contains(position))
    }

    fn main_screen(&self) -> Rect {
        self.screens.first().copied().unwrap_or_default()
    }

    fn choose(&mut self, mode: Mode) {
        if mode != Mode::Window || !self.windows.is_empty() {
            self.mode = mode;
        }
    }

    pub fn key(&mut self, key: Keysym) {
        match key {
            Keysym::s => self.choose(Mode::Area),
            Keysym::c => self.choose(Mode::Screen),
            Keysym::w => self.choose(Mode::Window),
            Keysym::p => self.shows_pointer = !self.shows_pointer,
            Keysym::v => self.toggle_video(),
            Keysym::Tab if self.mode == Mode::Window => {
                self.chosen_window = (self.chosen_window + 1) % self.windows.len().max(1);
            }
            _ => {}
        }
    }

    pub fn press(&mut self, position: Point) -> Pressed {
        let bar = bar_place(self.main_screen());
        if bar.contains(position) {
            let inside = Point::new(position.x - bar.x, position.y - bar.y);
            match BarButton::ALL.iter().find(|button| button.place().contains(inside)) {
                Some(BarButton::Mode(mode)) => self.choose(*mode),
                Some(BarButton::Video) => self.toggle_video(),
                Some(BarButton::Pointer) => self.shows_pointer = !self.shows_pointer,
                Some(BarButton::Shutter) => return Pressed::Shutter,
                None => {}
            }
            return Pressed::Nothing;
        }
        match self.mode {
            Mode::Area => {
                self.grab = Some(self.grab_at(position));
                if matches!(self.grab, Some(Grab::From(start)) if start == position) {
                    self.screen = self.screen_at(position).unwrap_or(self.screen);
                }
            }
            Mode::Screen => self.screen = self.screen_at(position).unwrap_or(self.screen),
            Mode::Window => {
                let found = self.windows.iter().position(|window| window.contains(position));
                self.chosen_window = found.unwrap_or(self.chosen_window);
            }
        }
        Pressed::Nothing
    }

    /// Returns what the pointer takes: a corner, the whole area or a new one.
    fn grab_at(&self, position: Point) -> Grab {
        let is_near = |corner: &Point| {
            (corner.x - position.x).abs() <= CORNER_REACH && (corner.y - position.y).abs() <= CORNER_REACH
        };
        let corners = corners(self.area);
        if let Some(index) = corners.iter().position(is_near) {
            // The corners are listed so that opposite ones are at the same distance from both ends.
            return Grab::From(corners[corners.len() - 1 - index]);
        }
        if self.area.contains(position) {
            Grab::Move(Point::new(position.x - self.area.x, position.y - self.area.y))
        } else {
            Grab::From(position)
        }
    }

    pub fn drag(&mut self, position: Point) {
        let screen = self.screen;
        match self.grab {
            Some(Grab::From(start)) => {
                let end = Point::new(
                    position.x.clamp(screen.x, screen.right()),
                    position.y.clamp(screen.y, screen.bottom()),
                );
                let (width, height) = ((start.x - end.x).abs(), (start.y - end.y).abs());
                if width >= SMALLEST_AREA && height >= SMALLEST_AREA {
                    self.area = Rect::new(start.x.min(end.x), start.y.min(end.y), width, height);
                }
            }
            Some(Grab::Move(hold)) => {
                let limited = |value: f32, start: f32, room: f32| value.clamp(start, start + room.max(0.0));
                self.area.x = limited(position.x - hold.x, screen.x, screen.width - self.area.width);
                self.area.y = limited(position.y - hold.y, screen.y, screen.height - self.area.height);
            }
            None => {}
        }
    }

    pub fn release(&mut self) {
        self.grab = None;
    }
}

#[derive(Default)]
pub struct ChooserPicture {
    hint: Cached<(Look, &'static str)>,
    bar: Cached<(Look, BarLook)>,
    line: Cached<Look>,
    handle: Cached<Look>,
}

impl ChooserPicture {
    /// Says what a program wants, above the bar.
    pub fn paint_hint(&mut self, hint: &'static str, screen: Size, painter: &mut Painter, scene: &mut Scene) {
        let picture = self.hint.get((painter.look, hint), |(_, hint)| {
            let palette = painter.dark_palette();
            let mut canvas = painter.canvas(HINT_SIZE);
            let rect = Rect::from_size(HINT_SIZE);
            canvas.fill_rounded(rect, HINT_SIZE.height / 2.0, palette.popover);
            let style = TextStyle::new(TEXT_SIZE, palette.text).align(Align::Center);
            painter.text.draw(&mut canvas, hint, rect, style);
            Texture::new(&canvas)
        });
        let x = ((screen.width - HINT_SIZE.width) / 2.0).round();
        let y = bar_place(Rect::from_size(screen)).y - HINT_GAP - HINT_SIZE.height;
        scene.picture(&picture, Rect::new(x, y, HINT_SIZE.width, HINT_SIZE.height), 1.0);
    }

    /// Paints the question on one screen.
    pub fn paint(&mut self, chooser: &Chooser, whole: Rect, shade: &Texture, painter: &mut Painter, scene: &mut Scene) {
        // The bar would be in the way while an area is drawn.
        if chooser.grab.is_none() && whole == chooser.main_screen() {
            let look = BarLook {
                mode: chooser.mode,
                is_video: chooser.is_video,
                shows_pointer: chooser.shows_pointer,
                has_windows: !chooser.windows.is_empty(),
            };
            let bar = self.bar.get((painter.look, look), |(_, look)| draw_bar(*look, painter));
            scene.picture(&bar, bar_place(whole), 1.0);
        }
        if whole != chooser.screen() {
            scene.picture(shade, whole, SHADE_OPACITY);
            return;
        }
        let Some(area) = chooser.area() else {
            return;
        };
        let line = self.line.get(painter.look, |_| {
            let size = Size::new(1.0, 1.0);
            let mut canvas = painter.canvas(size);
            canvas.fill(Rect::from_size(size), Color::WHITE);
            Texture::new(&canvas)
        });
        let handle = self.handle.get(painter.look, |_| {
            let mut canvas = painter.canvas(Size::new(HANDLE_RADIUS * 2.0, HANDLE_RADIUS * 2.0));
            canvas.fill_circle(Point::new(HANDLE_RADIUS, HANDLE_RADIUS), HANDLE_RADIUS, Color::WHITE);
            Texture::new(&canvas)
        });
        if chooser.mode == Mode::Area {
            for corner in corners(area) {
                let size = HANDLE_RADIUS * 2.0;
                let place = Rect::new(corner.x - HANDLE_RADIUS, corner.y - HANDLE_RADIUS, size, size);
                scene.picture(&handle, place, 1.0);
            }
        }
        let outside = Rect::new(
            area.x - BORDER_WIDTH,
            area.y - BORDER_WIDTH,
            area.width + BORDER_WIDTH * 2.0,
            area.height + BORDER_WIDTH * 2.0,
        );
        for side in around(area, outside) {
            scene.picture(&line, side, 1.0);
        }
        for side in around(outside, whole) {
            scene.picture(shade, side, SHADE_OPACITY);
        }
    }
}

fn draw_bar(look: BarLook, painter: &mut Painter) -> Texture {
    const TILE_RADIUS: f32 = 14.0;
    const LABEL_HEIGHT: f32 = 20.0;
    const LABEL_SIZE: f32 = 12.0;
    const SYMBOL_TOP: f32 = 10.0;
    const DISABLED_OPACITY: f32 = 0.4;
    let palette = painter.dark_palette();
    let mut canvas = painter.canvas(BAR_SIZE);
    canvas.fill_rounded(Rect::from_size(BAR_SIZE), BAR_RADIUS, palette.popover);
    for button in BarButton::ALL {
        let place = button.place();
        let (label, symbol) = match button {
            BarButton::Shutter if look.is_video == Some(true) => ("Record", "media-record-symbolic"),
            _ => button.face(),
        };
        let is_enabled = match button {
            BarButton::Mode(Mode::Window) => look.has_windows,
            BarButton::Video => look.is_video.is_some(),
            _ => true,
        };
        let is_on = match button {
            BarButton::Mode(mode) => mode == look.mode,
            BarButton::Video => look.is_video == Some(true),
            BarButton::Pointer => look.shows_pointer,
            BarButton::Shutter => false,
        };
        if button == BarButton::Shutter {
            canvas.fill_rounded(place, TILE_RADIUS, palette.accent);
        } else if is_on {
            canvas.fill_rounded(place, TILE_RADIUS, palette.control_hover);
        }
        let ink = if is_enabled {
            palette.text
        } else {
            palette.text.with_opacity(DISABLED_OPACITY)
        };
        let symbol_x = place.center().x - SYMBOL_SIZE / 2.0;
        let symbol_place = Rect::new(symbol_x, place.y + SYMBOL_TOP, SYMBOL_SIZE, SYMBOL_SIZE);
        painter.symbol(&mut canvas, symbol, symbol_place, ink);
        let label_place = Rect::new(place.x, place.bottom() - LABEL_HEIGHT - 4.0, place.width, LABEL_HEIGHT);
        let style = TextStyle::new(LABEL_SIZE, ink).align(Align::Center);
        painter.text.draw(&mut canvas, label, label_place, style);
    }
    Texture::new(&canvas)
}

/// Returns the four parts of a rectangle that lie around another one.
fn around(inner: Rect, outer: Rect) -> [Rect; 4] {
    let height = |top: f32, bottom: f32| (bottom - top).max(0.0);
    [
        Rect::new(outer.x, outer.y, outer.width, height(outer.y, inner.y)),
        Rect::new(
            outer.x,
            inner.bottom(),
            outer.width,
            height(inner.bottom(), outer.bottom()),
        ),
        Rect::new(outer.x, inner.y, height(outer.x, inner.x), inner.height),
        Rect::new(
            inner.right(),
            inner.y,
            height(inner.right(), outer.right()),
            inner.height,
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect::new(0.0, 0.0, 1600.0, 1000.0);
    const OTHER_SCREEN: Rect = Rect::new(1600.0, 0.0, 1280.0, 800.0);

    fn chooser() -> Chooser {
        let windows = vec![
            Rect::new(100.0, 100.0, 300.0, 200.0),
            Rect::new(200.0, 150.0, 900.0, 600.0),
        ];
        Chooser::new(vec![SCREEN, OTHER_SCREEN], windows, false, Some(false))
    }

    #[test]
    fn an_area_is_drawn_moved_and_resized() {
        let mut chooser = chooser();
        assert_eq!(chooser.area(), Some(Rect::new(400.0, 250.0, 800.0, 500.0)));
        chooser.press(Point::new(50.0, 50.0));
        chooser.release();
        assert_eq!(
            chooser.area(),
            Some(Rect::new(400.0, 250.0, 800.0, 500.0)),
            "a click changes nothing"
        );
        chooser.press(Point::new(50.0, 60.0));
        chooser.drag(Point::new(10.0, 20.0));
        assert_eq!(chooser.area(), Some(Rect::new(10.0, 20.0, 40.0, 40.0)));
        chooser.press(Point::new(30.0, 40.0));
        chooser.drag(Point::new(0.0, 140.0));
        assert_eq!(
            chooser.area(),
            Some(Rect::new(0.0, 120.0, 40.0, 40.0)),
            "it stays on the screen"
        );
        chooser.press(Point::new(39.0, 121.0));
        chooser.drag(Point::new(90.0, 100.0));
        assert_eq!(chooser.area(), Some(Rect::new(0.0, 100.0, 90.0, 60.0)));
    }

    #[test]
    fn the_picture_can_be_of_another_screen() {
        let mut chooser = chooser();
        assert_eq!(chooser.screen(), SCREEN);
        chooser.press(Point::new(1700.0, 50.0));
        chooser.drag(Point::new(1500.0, 900.0));
        assert_eq!(chooser.screen(), OTHER_SCREEN);
        assert_eq!(
            chooser.area(),
            Some(Rect::new(1600.0, 50.0, 100.0, 750.0)),
            "one screen at a time"
        );
        chooser.release();
        chooser.choose(Mode::Screen);
        chooser.press(Point::new(5.0, 5.0));
        assert_eq!((chooser.screen(), chooser.area()), (SCREEN, None));
    }

    #[test]
    fn buttons_choose_what_the_picture_shows() {
        let mut chooser = chooser();
        let bar = bar_place(SCREEN);
        let middle = |button: BarButton| {
            let center = button.place().center();
            Point::new(bar.x + center.x, bar.y + center.y)
        };
        chooser.press(middle(BarButton::Mode(Mode::Screen)));
        assert_eq!(chooser.area(), None);
        chooser.press(middle(BarButton::Mode(Mode::Window)));
        chooser.press(Point::new(800.0, 400.0));
        assert_eq!(chooser.area(), Some(Rect::new(200.0, 150.0, 900.0, 600.0)));
        chooser.press(middle(BarButton::Pointer));
        assert!(chooser.shows_pointer());
        chooser.press(middle(BarButton::Video));
        assert!(chooser.is_video());
        assert_eq!(chooser.press(middle(BarButton::Shutter)), Pressed::Shutter);
        let last = BarButton::Shutter.place();
        assert!(last.right() <= BAR_SIZE.width - BAR_PADDING + TILE_GAP);
    }

    #[test]
    fn four_sides_fill_the_space_around_an_area() {
        let (inner, outer) = (Rect::new(10.0, 20.0, 30.0, 40.0), Rect::new(0.0, 0.0, 100.0, 100.0));
        let surface = |rect: &Rect| rect.width * rect.height;
        let sides: f32 = around(inner, outer).iter().map(surface).sum();
        assert_eq!(sides + surface(&inner), surface(&outer));
    }
}
