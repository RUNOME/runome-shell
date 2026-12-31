//! What a picture or video shows, as the user chooses it.

use std::time::{Duration, Instant};

use rmutter::{CursorIcon, Keysym};
use rtk::{Point, Rect, Size};

use crate::window_layout;

/// A smaller area counts as a click that chooses nothing.
const SMALLEST_AREA: f32 = 8.0;
/// How much of the screen the first area covers.
const FIRST_AREA_SHARE: f32 = 0.25;
/// How far from an edge or corner of the area the pointer can take it.
const EDGE_REACH: f32 = 14.0;
/// Room around the windows to choose from.
const WINDOWS_MARGIN: f32 = 36.0;
/// How long the pointer rests on a button before its hint appears.
const HINT_DELAY: Duration = Duration::from_millis(300);

pub const PANEL_SIZE: Size = Size::new(328.0, 168.0);
const PANEL_BOTTOM: f32 = 59.0;
/// The switch between a photo and a video, inside the panel.
pub const KIND_SWITCH: Rect = Rect::new(18.0, 114.0, 89.0, 34.0);

/// What the picture shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Mode {
    #[default]
    Area,
    Screen,
    Window,
}

/// Something in the panel that can be pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Mode(Mode),
    Photo,
    Video,
    Shutter,
    Pointer,
    Close,
}

impl Control {
    /// The front ones come first.
    pub const ALL: [Control; 8] = [
        Control::Close,
        Control::Mode(Mode::Area),
        Control::Mode(Mode::Screen),
        Control::Mode(Mode::Window),
        Control::Photo,
        Control::Video,
        Control::Shutter,
        Control::Pointer,
    ];

    /// Returns where it is in the panel, over whose corner the last one sticks out.
    pub fn place(self) -> Rect {
        const MODE_TOP: f32 = 19.0;
        const MODE_SIZE: Size = Size::new(89.0, 76.0);
        const MODE_DISTANCE: f32 = 101.0;
        const KIND_SIZE: Size = Size::new(40.0, 28.0);
        const KIND_MARGIN: f32 = 3.0;
        const SHUTTER_SIZE: f32 = 48.0;
        const POINTER_X: f32 = 289.0;
        const POINTER_SIZE: f32 = 40.0;
        const CLOSE_CENTER: Point = Point::new(322.0, 6.0);
        const CLOSE_SIZE: f32 = 48.0;
        let mode = |index: f32| {
            let x = KIND_SWITCH.x + index * MODE_DISTANCE;
            Rect::new(x, MODE_TOP, MODE_SIZE.width, MODE_SIZE.height)
        };
        let kind = |x: f32| Rect::new(x, KIND_SWITCH.y + KIND_MARGIN, KIND_SIZE.width, KIND_SIZE.height);
        let circle = |center: Point, size: f32| Rect::centered_at(center, Size::new(size, size));
        let row_y = KIND_SWITCH.center().y;
        match self {
            Control::Mode(Mode::Area) => mode(0.0),
            Control::Mode(Mode::Screen) => mode(1.0),
            Control::Mode(Mode::Window) => mode(2.0),
            Control::Photo => kind(KIND_SWITCH.x + KIND_MARGIN),
            Control::Video => kind(KIND_SWITCH.right() - KIND_MARGIN - KIND_SIZE.width),
            Control::Shutter => circle(Point::new(PANEL_SIZE.width / 2.0, row_y), SHUTTER_SIZE),
            Control::Pointer => circle(Point::new(POINTER_X, row_y), POINTER_SIZE),
            Control::Close => circle(CLOSE_CENTER, CLOSE_SIZE),
        }
    }

    /// Returns what the hint of the button says.
    pub fn hint(self) -> Option<&'static str> {
        match self {
            Control::Mode(Mode::Area) => Some("Area Selection"),
            Control::Mode(Mode::Screen) => Some("Screen Selection"),
            Control::Mode(Mode::Window) => Some("Window Selection"),
            Control::Photo => Some("Take Screenshot"),
            Control::Video => Some("Record Screen"),
            Control::Shutter => Some("Capture"),
            Control::Pointer => Some("Show Pointer"),
            Control::Close => None,
        }
    }
}

/// What a press of the button did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pressed {
    Nothing,
    /// The user wants the picture now.
    Shutter,
    Close,
}

/// What the pointer changes while the button is held.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Grab {
    /// Stretches the area from the sides that stay where they are.
    Stretch { x: Option<f32>, y: Option<f32> },
    /// Moves the area, whose corner was this far from the pointer.
    Move(Point),
}

/// What is the same the next time.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Remembered {
    mode: Mode,
    area: Option<Rect>,
    pub shows_pointer: bool,
}

/// A window to choose, with the place where it is shown for that.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShownWindow {
    pub screen: Rect,
    pub place: Rect,
}

/// What the user chose.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Choice {
    /// A part of a screen.
    Area {
        screen: Rect,
        area: Rect,
    },
    Screen(Rect),
    /// The number of a window.
    Window(usize),
}

/// The question what the user wants a picture of.
#[derive(Debug)]
pub struct Chooser {
    /// Every screen, starting with the main one.
    screens: Vec<Rect>,
    screen: Rect,
    mode: Mode,
    grab: Option<Grab>,
    area: Rect,
    /// The front window comes first.
    windows: Vec<ShownWindow>,
    chosen_window: usize,
    shows_pointer: bool,
    /// Whether the user wants a video, or nothing when only a picture is possible.
    is_video: Option<bool>,
    pointer: Point,
    hovered: Option<(Control, Instant)>,
}

/// Moves windows apart so that all of them can be seen.
fn spread(windows: &[Rect], screens: &[Rect]) -> Vec<ShownWindow> {
    let main = screens.first().copied().unwrap_or_default();
    let screen_of = |window: &Rect| {
        let screen = screens.iter().find(|screen| screen.contains(window.center()));
        screen.copied().unwrap_or(main)
    };
    let mut shown: Vec<ShownWindow> = windows
        .iter()
        .map(|window| ShownWindow {
            screen: screen_of(window),
            place: *window,
        })
        .collect();
    for screen in screens {
        let here: Vec<usize> = (0..shown.len())
            .filter(|index| shown[*index].screen == *screen)
            .collect();
        let frames: Vec<Rect> = here.iter().map(|index| windows[*index]).collect();
        let bottom = if *screen == main {
            panel_place(main).y
        } else {
            screen.bottom()
        };
        let area = Rect::new(screen.x, screen.y, screen.width, bottom - screen.y).inset(WINDOWS_MARGIN);
        for (index, place) in here.into_iter().zip(window_layout::arrange(&frames, area)) {
            shown[index].place = place;
        }
    }
    shown
}

pub fn panel_place(screen: Rect) -> Rect {
    let x = ((screen.width - PANEL_SIZE.width) / 2.0).round();
    let y = screen.bottom() - PANEL_BOTTOM - PANEL_SIZE.height;
    Rect::new(screen.x + x, y, PANEL_SIZE.width, PANEL_SIZE.height)
}

fn first_area(screen: Rect) -> Rect {
    let size = Size::new(
        (screen.width * FIRST_AREA_SHARE).round(),
        (screen.height * FIRST_AREA_SHARE).round(),
    );
    let place = Rect::centered_at(screen.center(), size);
    Rect::new(place.x.round(), place.y.round(), size.width, size.height)
}

impl Chooser {
    /// Starts with what was used the last time, on the main screen, which is the first one.
    pub fn new(screens: Vec<Rect>, windows: &[Rect], last: Remembered, is_video: Option<bool>) -> Self {
        let main = screens.first().copied().unwrap_or_default();
        let holds = |screen: &&Rect, area: Rect| {
            area.x >= screen.x
                && area.y >= screen.y
                && area.right() <= screen.right()
                && area.bottom() <= screen.bottom()
        };
        let last_area = last
            .area
            .and_then(|area| Some((area, *screens.iter().find(|screen| holds(screen, area))?)));
        let (area, screen) = last_area.unwrap_or_else(|| (first_area(main), main));
        let mode = match last.mode {
            Mode::Window if windows.is_empty() => Mode::Screen,
            mode => mode,
        };
        Self {
            windows: spread(windows, &screens),
            screens,
            screen,
            mode,
            grab: None,
            area,
            chosen_window: 0,
            shows_pointer: last.shows_pointer,
            is_video,
            pointer: Point::default(),
            hovered: None,
        }
    }

    pub fn remembered(&self) -> Remembered {
        Remembered {
            mode: self.mode,
            area: Some(self.area),
            shows_pointer: self.shows_pointer,
        }
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn shows_pointer(&self) -> bool {
        self.shows_pointer
    }

    /// Returns whether the user wants a video, or nothing when only a picture is possible.
    pub fn is_video(&self) -> Option<bool> {
        self.is_video
    }

    pub fn windows(&self) -> &[ShownWindow] {
        &self.windows
    }

    pub fn is_dragging(&self) -> bool {
        self.grab.is_some()
    }

    pub fn choice(&self) -> Choice {
        match self.mode {
            Mode::Area => Choice::Area {
                screen: self.screen,
                area: self.area,
            },
            Mode::Screen => Choice::Screen(self.screen),
            Mode::Window => Choice::Window(self.chosen_window),
        }
    }

    pub fn main_screen(&self) -> Rect {
        self.screens.first().copied().unwrap_or_default()
    }

    /// Returns the button below the pointer.
    pub fn hovered(&self) -> Option<Control> {
        self.hovered.map(|(control, _)| control)
    }

    /// Returns the button whose hint is shown.
    pub fn explained(&self, now: Instant) -> Option<Control> {
        let (control, since) = self.hovered?;
        (now.saturating_duration_since(since) >= HINT_DELAY).then_some(control)
    }

    /// Returns how long it takes until a hint appears.
    pub fn until_hint(&self, now: Instant) -> Option<Duration> {
        let (_, since) = self.hovered?;
        let left = HINT_DELAY.saturating_sub(now.saturating_duration_since(since));
        (!left.is_zero()).then_some(left)
    }

    /// Returns the window below the pointer.
    pub fn hovered_window(&self) -> Option<usize> {
        let is_free = self.mode == Mode::Window && self.control_at(self.pointer).is_none();
        self.window_at(self.pointer).filter(|_| is_free)
    }

    fn window_at(&self, position: Point) -> Option<usize> {
        self.windows.iter().position(|window| window.place.contains(position))
    }

    fn screen_at(&self, position: Point) -> Option<Rect> {
        self.screens.iter().copied().find(|screen| screen.contains(position))
    }

    fn control_at(&self, position: Point) -> Option<Control> {
        let panel = panel_place(self.main_screen());
        let inside = Point::new(position.x - panel.x, position.y - panel.y);
        Control::ALL
            .into_iter()
            .find(|control| control.place().contains(inside) && self.is_possible(*control))
    }

    pub fn is_possible(&self, control: Control) -> bool {
        match control {
            Control::Mode(Mode::Window) => !self.windows.is_empty(),
            Control::Video => self.is_video.is_some(),
            _ => true,
        }
    }

    fn use_control(&mut self, control: Control) -> Pressed {
        if !self.is_possible(control) {
            return Pressed::Nothing;
        }
        match control {
            Control::Mode(mode) => self.mode = mode,
            Control::Photo => self.is_video = self.is_video.map(|_| false),
            Control::Video => self.is_video = Some(true),
            Control::Pointer => self.shows_pointer = !self.shows_pointer,
            Control::Shutter => return Pressed::Shutter,
            Control::Close => return Pressed::Close,
        }
        Pressed::Nothing
    }

    pub fn key(&mut self, key: Keysym) {
        let step = |x: f32, y: f32| Point::new(x, y);
        match key {
            Keysym::s => _ = self.use_control(Control::Mode(Mode::Area)),
            Keysym::c => _ = self.use_control(Control::Mode(Mode::Screen)),
            Keysym::w => _ = self.use_control(Control::Mode(Mode::Window)),
            Keysym::p => _ = self.use_control(Control::Pointer),
            Keysym::v => self.is_video = self.is_video.map(|is_video| !is_video),
            Keysym::Left => self.choose_beside(step(-1.0, 0.0)),
            Keysym::Right => self.choose_beside(step(1.0, 0.0)),
            Keysym::Up => self.choose_beside(step(0.0, -1.0)),
            Keysym::Down => self.choose_beside(step(0.0, 1.0)),
            Keysym::Tab if self.mode == Mode::Window => {
                self.chosen_window = (self.chosen_window + 1) % self.windows.len().max(1);
            }
            _ => {}
        }
    }

    /// Chooses the next window or screen in a direction.
    fn choose_beside(&mut self, step: Point) {
        match self.mode {
            Mode::Area => {}
            Mode::Screen => {
                let next = nearest(&self.screens, self.screen, step);
                self.screen = next.map_or(self.screen, |index| self.screens[index]);
            }
            Mode::Window => {
                let places: Vec<Rect> = self.windows.iter().map(|window| window.place).collect();
                if let Some(chosen) = places.get(self.chosen_window) {
                    self.chosen_window = nearest(&places, *chosen, step).unwrap_or(self.chosen_window);
                }
            }
        }
    }

    pub fn press(&mut self, position: Point, now: Instant) -> Pressed {
        self.point_at(position, now);
        if let Some(control) = self.control_at(position) {
            return self.use_control(control);
        }
        if panel_place(self.main_screen()).contains(position) {
            return Pressed::Nothing;
        }
        match self.mode {
            Mode::Area => {
                let grab = self.grab_at(position);
                if grab.is_none() {
                    self.screen = self.screen_at(position).unwrap_or(self.screen);
                }
                self.grab = Some(grab.unwrap_or(Grab::Stretch {
                    x: Some(position.x),
                    y: Some(position.y),
                }));
            }
            Mode::Screen => self.screen = self.screen_at(position).unwrap_or(self.screen),
            Mode::Window => self.chosen_window = self.window_at(position).unwrap_or(self.chosen_window),
        }
        Pressed::Nothing
    }

    /// Returns what the pointer takes of the area: a side, a corner or all of it.
    fn grab_at(&self, position: Point) -> Option<Grab> {
        let area = self.area;
        let is_near = |edge: f32, value: f32| (edge - value).abs() <= EDGE_REACH;
        let wide = Rect::new(
            area.x - EDGE_REACH,
            area.y - EDGE_REACH,
            area.width + EDGE_REACH * 2.0,
            area.height + EDGE_REACH * 2.0,
        );
        if !wide.contains(position) {
            return None;
        }
        // The side across from the one that is taken stays where it is.
        let fixed = |start: f32, end: f32, value: f32| match (is_near(start, value), is_near(end, value)) {
            (_, true) => Some(start),
            (true, false) => Some(end),
            (false, false) => None,
        };
        let x = fixed(area.x, area.right(), position.x);
        let y = fixed(area.y, area.bottom(), position.y);
        if x.is_none() && y.is_none() {
            return Some(Grab::Move(Point::new(position.x - area.x, position.y - area.y)));
        }
        Some(Grab::Stretch { x, y })
    }

    /// Returns the shape of the pointer, which says what a press would do.
    pub fn pointer_shape(&self) -> CursorIcon {
        let is_on_panel = panel_place(self.main_screen()).contains(self.pointer);
        if self.mode != Mode::Area || (self.grab.is_none() && (is_on_panel || self.hovered.is_some())) {
            return CursorIcon::Default;
        }
        let center = self.area.center();
        match self.grab.or_else(|| self.grab_at(self.pointer)) {
            None => CursorIcon::Crosshair,
            Some(Grab::Move(_)) => CursorIcon::Move,
            Some(Grab::Stretch { x: Some(_), y: None }) => CursorIcon::EwResize,
            Some(Grab::Stretch { x: None, y: Some(_) }) => CursorIcon::NsResize,
            Some(Grab::Stretch { .. }) => {
                let is_falling = (self.pointer.x < center.x) == (self.pointer.y < center.y);
                if is_falling {
                    CursorIcon::NwseResize
                } else {
                    CursorIcon::NeswResize
                }
            }
        }
    }

    /// Follows the pointer, which stretches or moves the area while it holds it.
    pub fn point_at(&mut self, position: Point, now: Instant) {
        self.pointer = position;
        if self.grab.is_some() {
            self.hovered = None;
            self.drag(position);
            return;
        }
        let control = self.control_at(position);
        if control != self.hovered() {
            self.hovered = control.map(|control| (control, now));
        }
    }

    fn drag(&mut self, position: Point) {
        let (screen, area) = (self.screen, self.area);
        match self.grab {
            Some(Grab::Stretch { x, y }) => {
                let between = |fixed: Option<f32>, value: f32, old: (f32, f32)| match fixed {
                    Some(fixed) => (fixed.min(value), (fixed - value).abs()),
                    None => old,
                };
                let end_x = position.x.clamp(screen.x, screen.right());
                let end_y = position.y.clamp(screen.y, screen.bottom());
                let (left, width) = between(x, end_x, (area.x, area.width));
                let (top, height) = between(y, end_y, (area.y, area.height));
                if width >= SMALLEST_AREA && height >= SMALLEST_AREA {
                    self.area = Rect::new(left, top, width, height);
                }
            }
            Some(Grab::Move(hold)) => {
                let limited = |value: f32, start: f32, room: f32| value.clamp(start, start + room.max(0.0));
                self.area.x = limited(position.x - hold.x, screen.x, screen.width - area.width);
                self.area.y = limited(position.y - hold.y, screen.y, screen.height - area.height);
            }
            None => {}
        }
    }

    pub fn release(&mut self) {
        self.grab = None;
    }
}

/// Returns the number of the closest place in a direction.
fn nearest(places: &[Rect], from: Rect, step: Point) -> Option<usize> {
    let way = |place: &Rect| {
        let (from, to) = (from.center(), place.center());
        Point::new(to.x - from.x, to.y - from.y)
    };
    let is_ahead = |way: Point| {
        let ahead = way.x * step.x + way.y * step.y;
        let aside = (way.x * step.y).abs() + (way.y * step.x).abs();
        ahead > 0.0 && ahead >= aside / 2.0
    };
    let ways = places.iter().map(way).enumerate().filter(|(_, way)| is_ahead(*way));
    let closest = ways.min_by(|(_, a), (_, b)| a.x.hypot(a.y).total_cmp(&b.x.hypot(b.y)));
    closest.map(|(index, _)| index)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect::new(0.0, 0.0, 1600.0, 1000.0);
    const OTHER_SCREEN: Rect = Rect::new(1600.0, 0.0, 1280.0, 800.0);
    const FIRST_AREA: Rect = Rect::new(600.0, 375.0, 400.0, 250.0);

    fn chooser() -> Chooser {
        let windows = [
            Rect::new(100.0, 100.0, 300.0, 200.0),
            Rect::new(200.0, 150.0, 900.0, 600.0),
            Rect::new(1700.0, 100.0, 300.0, 200.0),
        ];
        Chooser::new(vec![SCREEN, OTHER_SCREEN], &windows, Remembered::default(), Some(false))
    }

    fn area(chooser: &Chooser) -> Rect {
        match chooser.choice() {
            Choice::Area { area, .. } => area,
            other => panic!("{other:?} is no area"),
        }
    }

    fn drag(chooser: &mut Chooser, from: (f32, f32), to: (f32, f32)) {
        let now = Instant::now();
        chooser.press(Point::new(from.0, from.1), now);
        chooser.point_at(Point::new(to.0, to.1), now);
        chooser.release();
    }

    fn middle(control: Control) -> Point {
        let (panel, place) = (panel_place(SCREEN), control.place().center());
        Point::new(panel.x + place.x, panel.y + place.y)
    }

    #[test]
    fn an_area_is_drawn_moved_and_stretched() {
        let mut chooser = chooser();
        assert_eq!(area(&chooser), FIRST_AREA);
        drag(&mut chooser, (50.0, 50.0), (51.0, 50.0));
        assert_eq!(area(&chooser), FIRST_AREA, "a click changes nothing");
        drag(&mut chooser, (50.0, 60.0), (150.0, 220.0));
        assert_eq!(area(&chooser), Rect::new(50.0, 60.0, 100.0, 160.0));
        drag(&mut chooser, (100.0, 140.0), (0.0, 180.0));
        assert_eq!(
            area(&chooser),
            Rect::new(0.0, 100.0, 100.0, 160.0),
            "it stays on the screen"
        );
        drag(&mut chooser, (100.0, 180.0), (300.0, 500.0));
        assert_eq!(
            area(&chooser),
            Rect::new(0.0, 100.0, 300.0, 160.0),
            "a side moves one way"
        );
        drag(&mut chooser, (299.0, 101.0), (200.0, 50.0));
        assert_eq!(
            area(&chooser),
            Rect::new(0.0, 50.0, 200.0, 210.0),
            "a corner moves both ways"
        );
    }

    #[test]
    fn the_picture_can_be_of_another_screen() {
        let mut chooser = chooser();
        drag(&mut chooser, (1700.0, 50.0), (1500.0, 900.0));
        let expected = Choice::Area {
            screen: OTHER_SCREEN,
            area: Rect::new(1600.0, 50.0, 100.0, 750.0),
        };
        assert_eq!(chooser.choice(), expected, "one screen at a time");
        chooser.key(Keysym::c);
        assert_eq!(chooser.choice(), Choice::Screen(OTHER_SCREEN));
        chooser.key(Keysym::Left);
        assert_eq!(chooser.choice(), Choice::Screen(SCREEN));
        chooser.key(Keysym::Left);
        assert_eq!(chooser.choice(), Choice::Screen(SCREEN), "there is none further left");
    }

    #[test]
    fn windows_are_shown_apart_and_chosen() {
        let mut chooser = chooser();
        chooser.key(Keysym::w);
        assert_eq!(chooser.choice(), Choice::Window(0));
        let [first, second, third] = chooser.windows() else {
            panic!("all windows are shown");
        };
        assert!(first.place.right() <= second.place.x || second.place.right() <= first.place.x);
        assert!(second.place.bottom() < panel_place(SCREEN).y);
        assert!(OTHER_SCREEN.contains(third.place.center()));
        let place = second.place.center();
        chooser.press(place, Instant::now());
        assert_eq!(
            (chooser.choice(), chooser.hovered_window()),
            (Choice::Window(1), Some(1))
        );
    }

    #[test]
    fn buttons_choose_what_the_picture_shows() {
        let now = Instant::now();
        let mut chooser = chooser();
        chooser.press(middle(Control::Mode(Mode::Screen)), now);
        assert_eq!(chooser.choice(), Choice::Screen(SCREEN));
        chooser.press(middle(Control::Pointer), now);
        assert!(chooser.shows_pointer());
        chooser.press(middle(Control::Video), now);
        assert_eq!(chooser.is_video(), Some(true));
        chooser.press(middle(Control::Photo), now);
        assert_eq!(chooser.is_video(), Some(false));
        assert_eq!(chooser.press(middle(Control::Shutter), now), Pressed::Shutter);
        assert_eq!(chooser.press(middle(Control::Close), now), Pressed::Close);
        let free = panel_place(SCREEN).center();
        assert_eq!(chooser.press(free, now), Pressed::Nothing);
        assert_eq!(chooser.choice(), Choice::Screen(SCREEN));
    }

    #[test]
    fn a_hint_appears_when_the_pointer_rests() {
        let start = Instant::now();
        let mut chooser = chooser();
        chooser.point_at(middle(Control::Shutter), start);
        assert_eq!(
            (chooser.explained(start), chooser.until_hint(start)),
            (None, Some(HINT_DELAY))
        );
        let later = start + HINT_DELAY;
        chooser.point_at(middle(Control::Shutter), later);
        assert_eq!(
            (chooser.explained(later), chooser.until_hint(later)),
            (Some(Control::Shutter), None)
        );
        chooser.point_at(Point::default(), later);
        assert_eq!(chooser.explained(later + HINT_DELAY), None);
    }

    #[test]
    fn the_last_choice_is_remembered_while_it_fits() {
        let mut first = chooser();
        drag(&mut first, (50.0, 60.0), (150.0, 220.0));
        first.key(Keysym::p);
        let screens = vec![SCREEN];
        let next = Chooser::new(screens.clone(), &[], first.remembered(), Some(false));
        assert_eq!(
            (area(&next), next.shows_pointer()),
            (Rect::new(50.0, 60.0, 100.0, 160.0), true)
        );
        drag(&mut first, (1700.0, 50.0), (1900.0, 300.0));
        let next = Chooser::new(screens.clone(), &[], first.remembered(), Some(false));
        assert_eq!(area(&next), FIRST_AREA, "the other screen is gone");
        first.key(Keysym::w);
        let next = Chooser::new(screens, &[], first.remembered(), Some(false));
        assert_eq!(next.choice(), Choice::Screen(SCREEN), "there is no window");
    }

    #[test]
    fn the_pointer_shows_what_a_press_does() {
        let mut chooser = chooser();
        let mut shape_at = |x: f32, y: f32| {
            chooser.point_at(Point::new(x, y), Instant::now());
            chooser.pointer_shape()
        };
        assert_eq!(shape_at(10.0, 10.0), CursorIcon::Crosshair);
        assert_eq!(shape_at(800.0, 500.0), CursorIcon::Move);
        assert_eq!(shape_at(600.0, 500.0), CursorIcon::EwResize);
        assert_eq!(shape_at(800.0, 625.0), CursorIcon::NsResize);
        assert_eq!(shape_at(600.0, 375.0), CursorIcon::NwseResize);
        assert_eq!(shape_at(1000.0, 375.0), CursorIcon::NeswResize);
        let button = middle(Control::Shutter);
        assert_eq!(shape_at(button.x, button.y), CursorIcon::Default);
    }
}
