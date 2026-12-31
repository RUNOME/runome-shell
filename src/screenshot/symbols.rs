//! The symbols on the buttons that choose what a picture shows.

use rtk::{Canvas, Color, Point, Rect, Size};

use super::chooser::Mode;

const LINE_WIDTH: f32 = 1.8;
const CORNER_RADIUS: f32 = 4.0;

/// The colors of a symbol and of the button below it.
#[derive(Clone, Copy)]
pub struct Ink {
    pub line: Color,
    pub behind: Color,
}

/// Draws the symbol of a way to choose around a point.
pub fn draw_mode(mode: Mode, canvas: &mut Canvas, center: Point, ink: Ink) {
    match mode {
        Mode::Area => draw_selection(canvas, center, ink),
        Mode::Screen => draw_screen(canvas, center, ink),
        Mode::Window => draw_windows(canvas, center, ink),
    }
}

/// Draws a dashed frame with a ring at each corner.
fn draw_selection(canvas: &mut Canvas, center: Point, ink: Ink) {
    const SIZE: Size = Size::new(26.0, 20.0);
    const RING_RADIUS: f32 = 3.6;
    const DASH: f32 = 3.0;
    const DASHES_ACROSS: usize = 4;
    const DASHES_DOWN: usize = 3;
    let frame = Rect::centered_at(center, SIZE);
    let mut dashes = |from: Point, to: Point, count: usize| {
        let (width, height) = (to.x - from.x, to.y - from.y);
        let length = width.hypot(height);
        // The rings at the ends take their part of the side.
        let free = length - RING_RADIUS * 2.0;
        for index in 0..count {
            let middle = RING_RADIUS + free * (index as f32 + 0.5) / count as f32;
            let at =
                |distance: f32| Point::new(from.x + width * distance / length, from.y + height * distance / length);
            canvas.stroke_lines(
                &[at(middle - DASH / 2.0), at(middle + DASH / 2.0)],
                LINE_WIDTH,
                ink.line,
            );
        }
    };
    let corners = [
        Point::new(frame.x, frame.y),
        Point::new(frame.right(), frame.y),
        Point::new(frame.right(), frame.bottom()),
        Point::new(frame.x, frame.bottom()),
    ];
    dashes(corners[0], corners[1], DASHES_ACROSS);
    dashes(corners[1], corners[2], DASHES_DOWN);
    dashes(corners[3], corners[2], DASHES_ACROSS);
    dashes(corners[0], corners[3], DASHES_DOWN);
    for corner in corners {
        let ring = Rect::centered_at(corner, Size::new(RING_RADIUS * 2.0, RING_RADIUS * 2.0));
        canvas.stroke_rounded(ring, RING_RADIUS, LINE_WIDTH, ink.line);
    }
}

fn draw_screen(canvas: &mut Canvas, center: Point, ink: Ink) {
    const SIZE: Size = Size::new(30.0, 23.0);
    const FOOT_SIZE: Size = Size::new(8.0, 3.0);
    const RAISED_BY: f32 = 1.8;
    let glass = Rect::centered_at(Point::new(center.x, center.y - RAISED_BY), SIZE);
    canvas.stroke_rounded(glass, CORNER_RADIUS, LINE_WIDTH, ink.line);
    let (left, right) = (center.x - FOOT_SIZE.width / 2.0, center.x + FOOT_SIZE.width / 2.0);
    let (top, bottom) = (glass.bottom(), glass.bottom() + FOOT_SIZE.height);
    let foot = [(left, top), (left, bottom), (right, bottom), (right, top)].map(|(x, y)| Point::new(x, y));
    canvas.stroke_lines(&foot, LINE_WIDTH, ink.line);
}

/// Draws the cross that closes something.
pub fn draw_cross(canvas: &mut Canvas, center: Point, color: Color) {
    const REACH: f32 = 5.0;
    let at = |x: f32, y: f32| Point::new(center.x + x, center.y + y);
    canvas.stroke_lines(&[at(-REACH, -REACH), at(REACH, REACH)], LINE_WIDTH, color);
    canvas.stroke_lines(&[at(-REACH, REACH), at(REACH, -REACH)], LINE_WIDTH, color);
}

/// Draws a window that covers the corner of another one.
fn draw_windows(canvas: &mut Canvas, center: Point, ink: Ink) {
    const SIZE: Size = Size::new(25.0, 19.0);
    const SHIFT: Point = Point::new(3.6, 3.4);
    const SPACE: f32 = 1.6;
    let back = Rect::centered_at(Point::new(center.x - SHIFT.x, center.y - SHIFT.y), SIZE);
    let front = Rect::centered_at(Point::new(center.x + SHIFT.x, center.y + SHIFT.y), SIZE);
    canvas.stroke_rounded(back, CORNER_RADIUS, LINE_WIDTH, ink.line);
    canvas.fill_rounded(front.inset(-SPACE), CORNER_RADIUS + SPACE, ink.behind);
    canvas.stroke_rounded(front, CORNER_RADIUS, LINE_WIDTH, ink.line);
}

/// Draws a camera with a frame around it, for the button that takes a picture of the screen.
pub fn draw_capture(canvas: &mut Canvas, center: Point, color: Color, behind: Color) {
    const REACH: f32 = 6.4;
    const CORNER: f32 = 2.6;
    const CAMERA: Rect = Rect::new(-1.4, 0.2, 9.4, 7.0);
    const CAMERA_TOP: Rect = Rect::new(1.4, -1.2, 3.8, 3.0);
    const CAMERA_RADIUS: f32 = 1.6;
    const LENS_RADIUS: f32 = 1.7;
    let at = |x: f32, y: f32| Point::new(center.x + x, center.y + y);
    for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0)] {
        let (corner_x, corner_y) = (x * REACH, y * REACH);
        let corner = [
            at(corner_x, corner_y - y * CORNER),
            at(corner_x, corner_y),
            at(corner_x - x * CORNER, corner_y),
        ];
        canvas.stroke_lines(&corner, LINE_WIDTH, color);
    }
    let body = CAMERA.translated(center.x, center.y);
    canvas.fill_rounded(CAMERA_TOP.translated(center.x, center.y), 1.0, color);
    canvas.fill_rounded(body, CAMERA_RADIUS, color);
    canvas.fill_circle(body.center(), LENS_RADIUS, behind);
}

/// Draws the arrow of a mouse pointer.
pub fn draw_pointer(canvas: &mut Canvas, center: Point, color: Color) {
    const SIZE: Size = Size::new(10.0, 15.6);
    /// The corners of the arrow from its tip on.
    const CORNERS: [Point; 7] = [
        Point::new(0.0, 0.0),
        Point::new(0.0, 13.2),
        Point::new(3.0, 10.4),
        Point::new(5.2, 15.6),
        Point::new(7.6, 14.6),
        Point::new(5.4, 9.6),
        Point::new(10.0, 9.4),
    ];
    let start = Rect::centered_at(center, SIZE);
    let corners = CORNERS.map(|corner| Point::new(start.x + corner.x, start.y + corner.y));
    canvas.fill_shape(&corners, color);
}
