//! The bar at the top of the screen.

use jiff::ZonedDateTime;
use rmutter::Texture;
use rtk::{Align, Canvas, Color, Point, Rect, Size, TextStyle, Weight};

use crate::{
    layout::PANEL_HEIGHT,
    painter::{Cached, Look, Painter, TEXT_SIZE},
    scene::Scene,
    targets::Target,
};

const EDGE_MARGIN: f32 = 4.0;
const BUTTON_PADDING: f32 = 14.0;
const BUTTON_MARGIN: f32 = 3.0;
/// Free space on both sides of the time while there is a sign, which keeps the time in the middle.
const NOTICE_ROOM: f32 = 10.0;
const DOT_SIZE: f32 = 8.0;
const DOT_SPACING: f32 = 6.0;
const PILL_WIDTH: f32 = 36.0;
const SYMBOL_SIZE: f32 = 16.0;
const SYMBOL_SPACING: f32 = 8.0;
/// Between the symbol of the battery and its charge.
const CHARGE_SPACING: f32 = 5.0;
/// Free space between the sign that the screen is shared and the symbols.
const SIGN_SPACING: f32 = 6.0;
const IDLE_DOT_OPACITY: f32 = 0.5;

/// What the clock says about messages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Notice {
    #[default]
    None,
    /// Messages came that the user has not looked at.
    Unseen,
    /// Messages stay off the screen.
    DoNotDisturb,
}

/// Everything the panel shows.
#[derive(Clone, Debug, PartialEq)]
pub struct PanelContent {
    pub look: Look,
    pub width: f32,
    pub clock: String,
    /// The state of the computer, from left to right.
    pub symbols: Vec<String>,
    /// The charge of the battery after its symbol.
    pub charge: Option<String>,
    pub workspace_count: usize,
    pub active_workspace: usize,
    pub hovered: Option<Target>,
    /// The button whose menu is open.
    pub open: Option<Target>,
    pub is_transparent: bool,
    pub notice: Notice,
    /// Whether another program sees the screen.
    pub is_shared: bool,
    /// How long the video is that is being recorded.
    pub recording: Option<String>,
    /// Whether the keyboard on the screen is open, or nothing when it has no button.
    pub keyboard: Option<bool>,
    /// The letters of the keyboard layout, or nothing when there is only one.
    pub layout: Option<String>,
}

#[derive(Clone, Copy, Debug)]
pub struct PanelLayout {
    pub activities: Rect,
    pub clock: Rect,
    pub system: Rect,
    /// The sign that the screen is shared.
    pub sharing: Option<Rect>,
    /// The sign that a video is recorded.
    pub recording: Option<Rect>,
    pub keyboard: Option<Rect>,
    pub layout: Option<Rect>,
}

#[derive(Default)]
pub struct Panel {
    picture: Cached<PanelContent>,
}

/// How the user wants to read the time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClockStyle {
    pub is_24h: bool,
    pub has_weekday: bool,
    pub has_seconds: bool,
}

pub fn clock_text(now: &ZonedDateTime, style: ClockStyle) -> String {
    let date = if style.has_weekday { "%a %b %-d" } else { "%b %-d" };
    let time = match (style.is_24h, style.has_seconds) {
        (true, true) => "%H:%M:%S",
        (true, false) => "%H:%M",
        (false, true) => "%-I:%M:%S %p",
        (false, false) => "%-I:%M %p",
    };
    /// Two wide spaces keep the date and the time apart.
    const GAP: &str = "\u{2002}\u{2002}";
    format!("{}{GAP}{}", now.strftime(date), now.strftime(time))
}

fn layout(content: &PanelContent, painter: &mut Painter) -> PanelLayout {
    let dots = content.workspace_count.saturating_sub(1) as f32 * (DOT_SIZE + DOT_SPACING) + PILL_WIDTH;
    let notice_room = if content.notice == Notice::None {
        0.0
    } else {
        NOTICE_ROOM
    };
    let clock = painter.text.measure(&content.clock, clock_style()).width + notice_room * 2.0;
    let symbol_count = content.symbols.len() as f32;
    let charge = content.charge.as_ref().map_or(0.0, |charge| {
        painter.text.measure(charge, clock_style()).width.ceil() + CHARGE_SPACING
    });
    let system = symbol_count * SYMBOL_SIZE + (symbol_count - 1.0) * SYMBOL_SPACING + charge;
    let button = |x: f32, inner: f32| Rect::new(x, 0.0, inner + BUTTON_PADDING * 2.0, PANEL_HEIGHT);
    let system_width = system + BUTTON_PADDING * 2.0;
    let system = button(content.width - EDGE_MARGIN - system_width, system);
    let mut sign_x = system.x;
    let mut sign = |inner: Option<f32>| {
        inner.map(|inner| {
            sign_x -= SIGN_SPACING + inner + BUTTON_PADDING * 2.0;
            button(sign_x, inner)
        })
    };
    let recording = content.recording.as_ref().map(|length| {
        let width = painter.text.measure(length, clock_style()).width.ceil();
        width + SYMBOL_SPACING + SYMBOL_SIZE
    });
    let letters = content.layout.as_ref();
    let letters = letters.map(|letters| painter.text.measure(letters, clock_style()).width.ceil());
    PanelLayout {
        activities: if content.workspace_count == 0 {
            Rect::default()
        } else {
            button(EDGE_MARGIN, dots)
        },
        clock: button((content.width - clock) / 2.0 - BUTTON_PADDING, clock),
        system,
        recording: sign(recording),
        sharing: sign(content.is_shared.then_some(SYMBOL_SIZE)),
        keyboard: sign(content.keyboard.map(|_| SYMBOL_SIZE)),
        layout: sign(letters),
    }
}

fn clock_style() -> TextStyle {
    TextStyle::new(TEXT_SIZE, Color::WHITE).weight(Weight::Bold)
}

fn draw(content: &PanelContent, places: &PanelLayout, painter: &mut Painter) -> Texture {
    let palette = painter.dark_palette();
    let mut canvas = painter.canvas(Size::new(content.width, PANEL_HEIGHT));
    if !content.is_transparent {
        canvas.fill(Rect::new(0.0, 0.0, content.width, PANEL_HEIGHT), Color::BLACK);
    }
    let buttons = [
        (Target::Activities, places.activities),
        (Target::Clock, places.clock),
        (Target::SystemMenu, places.system),
    ];
    for (target, rect) in buttons {
        let color = if content.open == Some(target) {
            palette.control_hover
        } else if content.hovered == Some(target) {
            palette.control
        } else {
            continue;
        };
        let shape = Rect::new(rect.x, BUTTON_MARGIN, rect.width, rect.height - BUTTON_MARGIN * 2.0);
        canvas.fill_rounded(shape, shape.height / 2.0, color);
    }
    if let Some(sign) = places.sharing {
        let is_hovered = content.hovered == Some(Target::StopSharing);
        draw_sign(&mut canvas, (sign, ""), "screen-shared-symbolic", is_hovered, painter);
    }
    if let Some((sign, length)) = places.recording.zip(content.recording.as_deref()) {
        let is_hovered = content.hovered == Some(Target::StopRecording);
        draw_sign(
            &mut canvas,
            (sign, length),
            "media-playback-stop-symbolic",
            is_hovered,
            painter,
        );
    }
    if let Some(sign) = places.keyboard {
        let shape = Rect::new(sign.x, BUTTON_MARGIN, sign.width, sign.height - BUTTON_MARGIN * 2.0);
        if content.keyboard == Some(true) {
            canvas.fill_rounded(shape, shape.height / 2.0, palette.control_hover);
        } else if content.hovered == Some(Target::ScreenKeyboard) {
            canvas.fill_rounded(shape, shape.height / 2.0, palette.control);
        }
        let symbol = Rect::centered_at(sign.center(), Size::new(SYMBOL_SIZE, SYMBOL_SIZE));
        painter.symbol(&mut canvas, "input-keyboard-symbolic", symbol, palette.text);
    }
    draw_dots(&mut canvas, content, places.activities, palette.accent);
    painter.text.draw(
        &mut canvas,
        &content.clock,
        places.clock,
        clock_style().align(Align::Center),
    );
    if let Some((letters, place)) = content.layout.as_ref().zip(places.layout) {
        let style = clock_style().align(Align::Center);
        painter.text.draw(&mut canvas, letters, place, style);
    }
    draw_notice(&mut canvas, content.notice, places.clock, painter);
    let mut x = places.system.x + BUTTON_PADDING;
    for name in &content.symbols {
        let rect = Rect::new(x, (PANEL_HEIGHT - SYMBOL_SIZE) / 2.0, SYMBOL_SIZE, SYMBOL_SIZE);
        painter.symbol(&mut canvas, name, rect, palette.text);
        x += SYMBOL_SIZE;
        let charge = content.charge.as_ref().filter(|_| name.starts_with("battery-"));
        if let Some(charge) = charge {
            let width = painter.text.measure(charge, clock_style()).width.ceil();
            let place = Rect::new(x + CHARGE_SPACING, 0.0, width, PANEL_HEIGHT);
            painter.text.draw(&mut canvas, charge, place, clock_style());
            x = place.right();
        }
        x += SYMBOL_SPACING;
    }
    Texture::new(&canvas)
}

/// Draws a sign that has to stand out, with a symbol after its text.
fn draw_sign(canvas: &mut Canvas, (rect, text): (Rect, &str), symbol: &str, is_hovered: bool, painter: &mut Painter) {
    let palette = painter.dark_palette();
    let shape = Rect::new(rect.x, BUTTON_MARGIN, rect.width, rect.height - BUTTON_MARGIN * 2.0);
    let color = if is_hovered {
        palette.accent_hover
    } else {
        palette.accent
    };
    canvas.fill_rounded(shape, shape.height / 2.0, color);
    let x = rect.x + BUTTON_PADDING;
    let text_place = Rect::new(x, rect.y, rect.width - BUTTON_PADDING * 2.0, rect.height);
    let style = TextStyle {
        color: palette.accent_text,
        ..clock_style()
    };
    painter.text.draw(canvas, text, text_place, style);
    let symbol_x = rect.right() - BUTTON_PADDING - SYMBOL_SIZE;
    let symbol_place = Rect::new(symbol_x, (PANEL_HEIGHT - SYMBOL_SIZE) / 2.0, SYMBOL_SIZE, SYMBOL_SIZE);
    painter.symbol(canvas, symbol, symbol_place, palette.accent_text);
}

/// Draws a sign in the free space right of the time.
fn draw_notice(canvas: &mut Canvas, notice: Notice, clock: Rect, painter: &mut Painter) {
    const DOT_RADIUS: f32 = 3.0;
    const SIGN_SIZE: f32 = 12.0;
    let center = Point::new(clock.right() - (BUTTON_PADDING + NOTICE_ROOM) / 2.0, PANEL_HEIGHT / 2.0);
    match notice {
        Notice::None => {}
        Notice::Unseen => canvas.fill_circle(center, DOT_RADIUS, painter.dark_palette().accent),
        Notice::DoNotDisturb => {
            let rect = Rect::centered_at(center, Size::new(SIGN_SIZE, SIGN_SIZE));
            painter.symbol(canvas, "notifications-disabled-symbolic", rect, Color::WHITE);
        }
    }
}

/// Draws one dot for each workspace, wider for the one in view.
fn draw_dots(canvas: &mut Canvas, content: &PanelContent, button: Rect, active: Color) {
    let mut x = button.x + BUTTON_PADDING;
    for index in 0..content.workspace_count {
        let is_active = index == content.active_workspace;
        let (width, color) = if is_active {
            (PILL_WIDTH, active)
        } else {
            (DOT_SIZE, Color::WHITE.with_opacity(IDLE_DOT_OPACITY))
        };
        let rect = Rect::new(x, (PANEL_HEIGHT - DOT_SIZE) / 2.0, width, DOT_SIZE);
        canvas.fill_rounded(rect, DOT_SIZE / 2.0, color);
        x += width + DOT_SPACING;
    }
}

impl Panel {
    pub fn paint(&mut self, content: PanelContent, painter: &mut Painter, scene: &mut Scene) -> PanelLayout {
        let places = layout(&content, painter);
        let whole = Rect::new(0.0, 0.0, content.width, PANEL_HEIGHT);
        let has_workspaces = content.workspace_count > 0;
        let texture = self.picture.get(content, |content| draw(content, &places, painter));
        scene.picture(&texture, whole, 1.0);
        if has_workspaces {
            // The corner of the screen is the easiest place to hit.
            let corner = Rect::new(0.0, 0.0, places.activities.right(), PANEL_HEIGHT);
            scene.target(corner, Target::Activities);
        }
        scene.target(places.clock, Target::Clock);
        let system_width = whole.right() - places.system.x;
        scene.target(
            Rect::new(places.system.x, 0.0, system_width, PANEL_HEIGHT),
            Target::SystemMenu,
        );
        if let Some(sign) = places.sharing {
            scene.target(sign, Target::StopSharing);
        }
        if let Some(sign) = places.recording {
            scene.target(sign, Target::StopRecording);
        }
        if let Some(sign) = places.keyboard {
            scene.target(sign, Target::ScreenKeyboard);
        }
        if let Some(letters) = places.layout {
            scene.target(letters, Target::KeyboardLayout);
        }
        scene.target(whole, Target::Surface);
        places
    }
}

/// Returns where a menu below a panel button goes, kept on the screen.
pub fn menu_rect(button: Rect, size: Size, screen_width: f32) -> Rect {
    const MARGIN: f32 = 6.0;
    let center = Point::new(button.center().x, PANEL_HEIGHT + MARGIN + size.height / 2.0);
    let rect = Rect::centered_at(center, size);
    let last_x = (screen_width - size.width - MARGIN).max(MARGIN);
    Rect::new(rect.x.clamp(MARGIN, last_x).round(), rect.y, size.width, size.height)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menus_stay_on_the_screen() {
        let button = Rect::new(960.0, 0.0, 40.0, PANEL_HEIGHT);
        let rect = menu_rect(button, Size::new(320.0, 200.0), 1000.0);
        assert!(rect.right() <= 1000.0);
        assert!(rect.y >= PANEL_HEIGHT);
    }

    #[test]
    fn the_clock_shows_date_and_time() {
        let time = jiff::civil::date(2026, 3, 7)
            .at(14, 5, 0, 0)
            .in_tz("UTC")
            .expect("the time exists");
        assert_eq!(clock_text(&time, ClockStyle::default()), "Mar 7\u{2002}\u{2002}2:05 PM");
        let full = ClockStyle {
            is_24h: true,
            has_weekday: true,
            has_seconds: true,
        };
        assert!(clock_text(&time, full).ends_with("Mar 7\u{2002}\u{2002}14:05:00"));
    }
}
