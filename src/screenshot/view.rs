//! Draws the question what a picture shows.

use std::time::{Duration, Instant};

use rlibadwaita::{Animation, Easing};
use rmutter::{Texture, WindowId};
use rtk::{Align, Color, Point, Rect, Size, TextStyle};

use super::{
    chooser::{Choice, Chooser, Control, KIND_SWITCH, Mode, PANEL_SIZE, panel_place},
    symbols::{self, Ink},
};
use crate::{
    painter::{Cached, Look, Painter, TEXT_SIZE},
    scene::Scene,
};

const FADE_TIME: Duration = Duration::from_millis(200);
/// How much of the panel is left while the user drags an area below it.
const PANEL_WHILE_DRAGGING: f32 = 0.4;
const SHADE_OPACITY: f32 = 0.5;
const LINE_WIDTH: f32 = 2.0;
const HANDLE_RADIUS: f32 = 12.0;
/// The shadow around a handle, which keeps it visible on white.
const HANDLE_SHADOW: f32 = 2.0;
const HANDLE_SHADOW_OPACITY: f32 = 0.2;
const WINDOW_BORDER: f32 = 5.0;
const CHECK_SIZE: f32 = 48.0;
const PANEL_COLOR: Color = Color::from_rgb(0x2e_2e_33);
/// Space around the panel for the button that sticks out of its corner.
const PANEL_MARGIN: f32 = 24.0;

/// What the panel looks like.
#[derive(Clone, Copy, Debug, PartialEq)]
struct PanelLook {
    mode: Mode,
    is_video: Option<bool>,
    shows_pointer: bool,
    has_windows: bool,
    hovered: Option<Control>,
}

/// How a window to choose is marked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    Hovered,
    Chosen,
}

/// The pictures behind the question.
pub struct Behind<'a> {
    /// Darkens what is not on the picture.
    pub shade: &'a Texture,
    /// Behind the windows to choose from.
    pub backdrop: &'a Texture,
    /// The screen as it was when the question opened, or nothing to show it as it is now.
    pub frozen: Option<&'a Texture>,
}

pub struct View {
    /// How visible everything is, from 0 to 1.
    openness: Animation,
    panel_opacity: Animation,
    panel: Cached<(Look, PanelLook)>,
    hint: Cached<(Look, &'static str)>,
    hint_size: Size,
    reason: Cached<(Look, &'static str)>,
    reason_size: Size,
    line: Cached<Look>,
    handle: Cached<Look>,
    hovered_mark: Cached<(Look, Size)>,
    chosen_mark: Cached<(Look, Size)>,
}

impl View {
    /// Starts to appear.
    pub fn new() -> Self {
        let mut openness = Animation::resting_at(0.0, FADE_TIME, Easing::OutCubic);
        openness.animate_to(1.0, Instant::now());
        Self {
            openness,
            panel_opacity: Animation::resting_at(1.0, FADE_TIME, Easing::OutCubic),
            panel: Cached::default(),
            hint: Cached::default(),
            hint_size: Size::default(),
            reason: Cached::default(),
            reason_size: Size::default(),
            line: Cached::default(),
            handle: Cached::default(),
            hovered_mark: Cached::default(),
            chosen_mark: Cached::default(),
        }
    }

    pub fn disappear(&mut self, now: Instant) {
        self.openness.animate_to(0.0, now);
    }

    pub fn is_gone(&self, now: Instant) -> bool {
        self.openness.target() == 0.0 && !self.openness.is_running(now)
    }

    pub fn is_animating(&self, now: Instant) -> bool {
        self.openness.is_running(now) || self.panel_opacity.is_running(now)
    }

    /// Lets the panel fade while an area is dragged that may lie below it.
    pub fn follow(&mut self, is_dragging: bool, now: Instant) {
        let wanted = if is_dragging { PANEL_WHILE_DRAGGING } else { 1.0 };
        if self.panel_opacity.target() != wanted {
            self.panel_opacity.animate_to(wanted, now);
        }
    }

    /// Says at the top of the screen why the question appeared.
    pub fn paint_reason(&mut self, reason: &'static str, screen: Rect, painter: &mut Painter, scene: &mut Scene) {
        const TOP: f32 = 60.0;
        let size = &mut self.reason_size;
        let texture = self.reason.get((painter.look, reason), |(_, reason)| {
            let (texture, new_size) = draw_pill(reason, painter);
            *size = new_size;
            texture
        });
        let center = Point::new(screen.center().x, screen.y + TOP);
        scene.picture(&texture, Rect::centered_at(center, *size), 1.0);
    }

    /// Paints the question on one screen, front to back.
    pub fn paint(
        &mut self,
        chooser: &Chooser,
        (screen, now): (Rect, Instant),
        ids: &[WindowId],
        behind: &Behind,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        let openness = self.openness.value(now);
        if screen == chooser.main_screen() {
            self.paint_panel(chooser, now, painter, scene);
        }
        match chooser.choice() {
            Choice::Area { screen: chosen, area } if chosen == screen => {
                self.paint_area((area, screen), openness, behind, painter, scene);
            }
            Choice::Screen(chosen) if chosen == screen => {
                let line = self.line(painter);
                for side in around(screen.inset(LINE_WIDTH), screen) {
                    scene.picture(&line, side, openness);
                }
            }
            Choice::Window(chosen) => {
                self.paint_windows(chooser, (screen, chosen), ids, openness, painter, scene);
                scene.picture(behind.backdrop, screen, openness);
            }
            Choice::Area { .. } | Choice::Screen(_) => scene.picture(behind.shade, screen, SHADE_OPACITY * openness),
        }
        if let Some(frozen) = behind.frozen {
            scene.picture(frozen, screen, openness);
        }
    }

    fn paint_panel(&mut self, chooser: &Chooser, now: Instant, painter: &mut Painter, scene: &mut Scene) {
        const HINT_DISTANCE: f32 = 25.0;
        const HINT_MARGIN: f32 = 6.0;
        let opacity = self.openness.value(now) * self.panel_opacity.value(now);
        let screen = chooser.main_screen();
        let place = panel_place(screen);
        if let Some((control, text)) = chooser
            .explained(now)
            .and_then(|control| Some((control, control.hint()?)))
        {
            let size = &mut self.hint_size;
            let texture = self.hint.get((painter.look, text), |(_, text)| {
                let (texture, new_size) = draw_pill(text, painter);
                *size = new_size;
                texture
            });
            let button = control.place().translated(place.x, place.y);
            let x = button.center().x - size.width / 2.0;
            let x = x.clamp(screen.x + HINT_MARGIN, screen.right() - size.width - HINT_MARGIN);
            let y = button.y - HINT_DISTANCE - size.height;
            scene.picture(
                &texture,
                Rect::new(x.round(), y.round(), size.width, size.height),
                opacity,
            );
        }
        let look = PanelLook {
            mode: chooser.mode(),
            is_video: chooser.is_video(),
            shows_pointer: chooser.shows_pointer(),
            has_windows: !chooser.windows().is_empty(),
            hovered: chooser.hovered(),
        };
        let panel = self
            .panel
            .get((painter.look, look), |(_, look)| draw_panel(*look, painter));
        scene.picture(&panel, place.inset(-PANEL_MARGIN), opacity);
    }

    fn line(&mut self, painter: &Painter) -> Texture {
        self.line.get(painter.look, |_| {
            let size = Size::new(1.0, 1.0);
            let mut canvas = painter.canvas(size);
            canvas.fill(Rect::from_size(size), Color::WHITE);
            Texture::new(&canvas)
        })
    }

    fn paint_area(
        &mut self,
        (area, screen): (Rect, Rect),
        openness: f32,
        behind: &Behind,
        painter: &Painter,
        scene: &mut Scene,
    ) {
        let handle = self.handle.get(painter.look, |_| {
            let radius = HANDLE_RADIUS + HANDLE_SHADOW;
            let mut canvas = painter.canvas(Size::new(radius * 2.0, radius * 2.0));
            let center = Point::new(radius, radius);
            canvas.fill_circle(center, radius, Color::BLACK.with_opacity(HANDLE_SHADOW_OPACITY));
            canvas.fill_circle(center, HANDLE_RADIUS, Color::WHITE);
            Texture::new(&canvas)
        });
        let size = (HANDLE_RADIUS + HANDLE_SHADOW) * 2.0;
        for (x, y) in [
            (area.x, area.y),
            (area.right(), area.y),
            (area.x, area.bottom()),
            (area.right(), area.bottom()),
        ] {
            let place = Rect::centered_at(Point::new(x, y), Size::new(size, size));
            scene.picture(&handle, place, openness);
        }
        let line = self.line(painter);
        let outside = area.inset(-LINE_WIDTH);
        for side in around(area, outside) {
            scene.picture(&line, side, openness);
        }
        for side in around(outside, screen) {
            scene.picture(behind.shade, side, SHADE_OPACITY * openness);
        }
    }

    fn paint_windows(
        &mut self,
        chooser: &Chooser,
        (screen, chosen): (Rect, usize),
        ids: &[WindowId],
        openness: f32,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        let hovered = chooser.hovered_window();
        for (index, (window, id)) in chooser.windows().iter().zip(ids).enumerate() {
            if window.screen != screen {
                continue;
            }
            let mark = match index {
                _ if index == chosen => Some(Mark::Chosen),
                _ if Some(index) == hovered => Some(Mark::Hovered),
                _ => None,
            };
            if let Some(mark) = mark {
                let cache = match mark {
                    Mark::Hovered => &mut self.hovered_mark,
                    Mark::Chosen => &mut self.chosen_mark,
                };
                let place = window.place.inset(-WINDOW_BORDER);
                let texture = cache.get((painter.look, place.size()), |(_, size)| {
                    draw_mark(mark, *size, painter)
                });
                scene.picture(&texture, place, openness);
            }
            scene.faded_window(*id, window.place, openness);
        }
    }
}

/// Draws a line of text on a dark pill, like the hints of buttons.
fn draw_pill(text: &str, painter: &mut Painter) -> (Texture, Size) {
    const HEIGHT: f32 = 31.0;
    const PADDING: f32 = 12.0;
    const OPACITY: f32 = 0.95;
    let style = TextStyle::new(TEXT_SIZE, Color::WHITE).align(Align::Center);
    let width = (painter.text.measure(text, style).width + PADDING * 2.0).ceil();
    let size = Size::new(width, HEIGHT);
    let mut canvas = painter.canvas(size);
    let rect = Rect::from_size(size);
    canvas.fill_rounded(rect, HEIGHT / 2.0, Color::BLACK.with_opacity(OPACITY));
    painter.text.draw(&mut canvas, text, rect, style);
    (Texture::new(&canvas), size)
}

/// Draws the border around a window, with a check mark on the chosen one.
fn draw_mark(mark: Mark, size: Size, painter: &mut Painter) -> Texture {
    const RADIUS: f32 = 17.0;
    const TINT_OPACITY: f32 = 0.2;
    const HOVER_OPACITY: f32 = 0.6;
    const CHECK_SYMBOL_SIZE: f32 = 20.0;
    let palette = painter.dark_palette();
    let mut canvas = painter.canvas(size);
    let whole = Rect::from_size(size);
    if mark == Mark::Hovered {
        canvas.stroke_rounded(whole, RADIUS, WINDOW_BORDER, palette.accent.with_opacity(HOVER_OPACITY));
        return Texture::new(&canvas);
    }
    let inside = whole.inset(WINDOW_BORDER);
    canvas.fill_rounded(
        inside,
        RADIUS - WINDOW_BORDER,
        palette.accent.with_opacity(TINT_OPACITY),
    );
    canvas.stroke_rounded(whole, RADIUS, WINDOW_BORDER, palette.accent);
    canvas.fill_circle(whole.center(), CHECK_SIZE / 2.0, palette.accent);
    let symbol = Rect::centered_at(whole.center(), Size::new(CHECK_SYMBOL_SIZE, CHECK_SYMBOL_SIZE));
    painter.symbol(&mut canvas, "object-select-symbolic", symbol, Color::WHITE);
    Texture::new(&canvas)
}

fn draw_panel(look: PanelLook, painter: &mut Painter) -> Texture {
    const RADIUS: f32 = 32.0;
    const CLOSE_COLOR: u32 = 0x3f_3f_45;
    const HOVERED_CLOSE_COLOR: u32 = 0x4d_4d_54;
    const BORDER_OPACITY: f32 = 0.04;
    const SWITCH_OPACITY: f32 = 0.1;
    let palette = painter.dark_palette();
    let margin = Size::new(
        PANEL_SIZE.width + PANEL_MARGIN * 2.0,
        PANEL_SIZE.height + PANEL_MARGIN * 2.0,
    );
    let mut canvas = painter.canvas(margin);
    let panel = Rect::from_size(margin).inset(PANEL_MARGIN);
    canvas.fill_rounded(panel, RADIUS, PANEL_COLOR);
    canvas.stroke_rounded(panel, RADIUS, 1.0, Color::WHITE.with_opacity(BORDER_OPACITY));
    let kinds = KIND_SWITCH.translated(panel.x, panel.y);
    canvas.fill_rounded(kinds, kinds.height / 2.0, Color::WHITE.with_opacity(SWITCH_OPACITY));
    for control in Control::ALL.into_iter().rev() {
        let place = control.place().translated(panel.x, panel.y);
        let is_hovered = look.hovered == Some(control);
        match control {
            Control::Mode(mode) => draw_mode(mode, place, look, painter, &mut canvas),
            Control::Photo | Control::Video => draw_kind(control, place, look, painter, &mut canvas),
            Control::Shutter => draw_shutter(place, look, &mut canvas),
            Control::Pointer => {
                if let Some(color) = button_color(look.shows_pointer, is_hovered) {
                    canvas.fill_circle(place.center(), place.width / 2.0, color);
                }
                symbols::draw_pointer(&mut canvas, place.center(), palette.text);
            }
            Control::Close => {
                let color = if is_hovered { HOVERED_CLOSE_COLOR } else { CLOSE_COLOR };
                canvas.fill_circle(place.center(), place.width / 2.0, Color::from_rgb(color));
                symbols::draw_cross(&mut canvas, place.center(), palette.text);
            }
        }
    }
    Texture::new(&canvas)
}

/// Returns the color of a button, or nothing when only its symbol is visible.
fn button_color(is_on: bool, is_hovered: bool) -> Option<Color> {
    const ONE_REASON: u32 = 0x41_41_48;
    const BOTH_REASONS: u32 = 0x51_51_5a;
    match (is_on, is_hovered) {
        (true, true) => Some(Color::from_rgb(BOTH_REASONS)),
        (true, false) | (false, true) => Some(Color::from_rgb(ONE_REASON)),
        (false, false) => None,
    }
}

fn draw_mode(mode: Mode, place: Rect, look: PanelLook, painter: &mut Painter, canvas: &mut rtk::Canvas) {
    const RADIUS: f32 = 14.0;
    const SYMBOL_Y: f32 = 28.0;
    const LABEL_Y: f32 = 56.0;
    const LABEL_HEIGHT: f32 = 20.0;
    const LABEL_TEXT_SIZE: f32 = 12.0;
    const IMPOSSIBLE_OPACITY: f32 = 0.5;
    let palette = painter.dark_palette();
    let is_possible = mode != Mode::Window || look.has_windows;
    let is_hovered = look.hovered == Some(Control::Mode(mode));
    let color = button_color(mode == look.mode, is_hovered);
    if let Some(color) = color {
        canvas.fill_rounded(place, RADIUS, color);
    }
    let ink = if is_possible {
        palette.text
    } else {
        palette.text.with_opacity(IMPOSSIBLE_OPACITY)
    };
    let symbol_center = Point::new(place.center().x, place.y + SYMBOL_Y);
    let behind = color.unwrap_or(PANEL_COLOR);
    symbols::draw_mode(mode, canvas, symbol_center, Ink { line: ink, behind });
    let label = match mode {
        Mode::Area => "Selection",
        Mode::Screen => "Screen",
        Mode::Window => "Window",
    };
    let label_place = Rect::new(
        place.x,
        place.y + LABEL_Y - LABEL_HEIGHT / 2.0,
        place.width,
        LABEL_HEIGHT,
    );
    let style = TextStyle::new(LABEL_TEXT_SIZE, ink).align(Align::Center);
    painter.text.draw(canvas, label, label_place, style);
}

/// Draws one half of the switch between a photo and a video.
fn draw_kind(control: Control, place: Rect, look: PanelLook, painter: &mut Painter, canvas: &mut rtk::Canvas) {
    const SYMBOL_SIZE: f32 = 16.0;
    const IMPOSSIBLE_OPACITY: f32 = 0.5;
    const HOVERED_OPACITY: f32 = 0.09;
    let is_video = control == Control::Video;
    let is_chosen = is_video == (look.is_video == Some(true));
    let ink = match (is_chosen, look.is_video) {
        (true, _) => PANEL_COLOR,
        (false, Some(_)) => Color::WHITE,
        (false, None) => Color::WHITE.with_opacity(IMPOSSIBLE_OPACITY),
    };
    let light = match (is_chosen, look.hovered == Some(control)) {
        (true, _) => 1.0,
        (false, true) => HOVERED_OPACITY,
        (false, false) => 0.0,
    };
    canvas.fill_rounded(place, place.height / 2.0, Color::WHITE.with_opacity(light));
    let symbol = if is_video {
        "camera-video-symbolic"
    } else {
        "camera-photo-symbolic"
    };
    let symbol_place = Rect::centered_at(place.center(), Size::new(SYMBOL_SIZE, SYMBOL_SIZE));
    painter.symbol(canvas, symbol, symbol_place, ink);
}

fn draw_shutter(place: Rect, look: PanelLook, canvas: &mut rtk::Canvas) {
    const RING_WIDTH: f32 = 4.0;
    const BUTTON_RADIUS: f32 = 16.0;
    const RECORD_COLOR: u32 = 0xc0_1c_28;
    const HOVERED_RECORD_COLOR: u32 = 0xa5_18_22;
    const HOVERED_COLOR: u32 = 0xcc_cc_cc;
    canvas.stroke_rounded(place, place.width / 2.0, RING_WIDTH, Color::WHITE);
    let color = match (look.is_video == Some(true), look.hovered == Some(Control::Shutter)) {
        (true, false) => Color::from_rgb(RECORD_COLOR),
        (true, true) => Color::from_rgb(HOVERED_RECORD_COLOR),
        (false, true) => Color::from_rgb(HOVERED_COLOR),
        (false, false) => Color::WHITE,
    };
    canvas.fill_circle(place.center(), BUTTON_RADIUS, color);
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

    #[test]
    fn four_sides_fill_the_space_around_an_area() {
        let (inner, outer) = (Rect::new(10.0, 20.0, 30.0, 40.0), Rect::new(0.0, 0.0, 100.0, 100.0));
        let surface = |rect: &Rect| rect.width * rect.height;
        let sides: f32 = around(inner, outer).iter().map(surface).sum();
        assert_eq!(sides + surface(&inner), surface(&outer));
    }
}
