//! The bar at the top of the screen.

use jiff::ZonedDateTime;
use rmutter::Texture;
use rtk::{Align, Canvas, Color, Point, Rect, Size, TextStyle, Weight};

use crate::{
    layout::PANEL_HEIGHT,
    painter::{Cached, Look, Painter, TEXT_SIZE},
    scene::Scene,
    status::Status,
    targets::Target,
};

const EDGE_MARGIN: f32 = 4.0;
const BUTTON_PADDING: f32 = 14.0;
const BUTTON_MARGIN: f32 = 3.0;
/// Free space on both sides of the time, so it stays in the middle when a sign appears.
const NOTICE_ROOM: f32 = 10.0;
const DOT_SIZE: f32 = 8.0;
const DOT_SPACING: f32 = 6.0;
const PILL_WIDTH: f32 = 36.0;
const SYMBOL_SIZE: f32 = 16.0;
const SYMBOL_SPACING: f32 = 8.0;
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
    pub status: Status,
    pub workspace_count: usize,
    pub active_workspace: usize,
    pub hovered: Option<Target>,
    /// The button whose menu is open.
    pub open: Option<Target>,
    pub is_transparent: bool,
    pub notice: Notice,
}

#[derive(Clone, Copy, Debug)]
pub struct PanelLayout {
    pub activities: Rect,
    pub clock: Rect,
    pub system: Rect,
}

#[derive(Default)]
pub struct Panel {
    picture: Cached<PanelContent>,
}

pub fn clock_text(now: &ZonedDateTime) -> String {
    now.strftime("%b %-d  %-I:%M %p").to_string()
}

fn symbols(status: &Status) -> Vec<String> {
    let mut names = vec![status.network.symbol().to_owned()];
    names.extend(status.battery.map(|battery| battery.symbol()));
    names.push("system-shutdown-symbolic".to_owned());
    names
}

fn layout(content: &PanelContent, painter: &mut Painter) -> PanelLayout {
    let dots = content.workspace_count.saturating_sub(1) as f32 * (DOT_SIZE + DOT_SPACING) + PILL_WIDTH;
    let clock = painter.text.measure(&content.clock, clock_style()).width + NOTICE_ROOM * 2.0;
    let symbol_count = symbols(&content.status).len() as f32;
    let system = symbol_count * SYMBOL_SIZE + (symbol_count - 1.0) * SYMBOL_SPACING;
    let button = |x: f32, inner: f32| Rect::new(x, 0.0, inner + BUTTON_PADDING * 2.0, PANEL_HEIGHT);
    let system_width = system + BUTTON_PADDING * 2.0;
    PanelLayout {
        activities: button(EDGE_MARGIN, dots),
        clock: button((content.width - clock) / 2.0 - BUTTON_PADDING, clock),
        system: button(content.width - EDGE_MARGIN - system_width, system),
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
    draw_dots(&mut canvas, content, places.activities);
    painter.text.draw(
        &mut canvas,
        &content.clock,
        places.clock,
        clock_style().align(Align::Center),
    );
    draw_notice(&mut canvas, content.notice, places.clock, painter);
    let mut x = places.system.x + BUTTON_PADDING;
    for name in symbols(&content.status) {
        let rect = Rect::new(x, (PANEL_HEIGHT - SYMBOL_SIZE) / 2.0, SYMBOL_SIZE, SYMBOL_SIZE);
        painter.symbol(&mut canvas, &name, rect, palette.text);
        x += SYMBOL_SIZE + SYMBOL_SPACING;
    }
    Texture::new(&canvas)
}

/// Draws a sign in the free space right of the time.
fn draw_notice(canvas: &mut Canvas, notice: Notice, clock: Rect, painter: &mut Painter) {
    const DOT_RADIUS: f32 = 3.0;
    const SIGN_SIZE: f32 = 12.0;
    let center = Point::new(clock.right() - (BUTTON_PADDING + NOTICE_ROOM) / 2.0, PANEL_HEIGHT / 2.0);
    match notice {
        Notice::None => {}
        Notice::Unseen => canvas.fill_circle(center, DOT_RADIUS, Color::WHITE),
        Notice::DoNotDisturb => {
            let rect = Rect::centered_at(center, Size::new(SIGN_SIZE, SIGN_SIZE));
            painter.symbol(canvas, "notifications-disabled-symbolic", rect, Color::WHITE);
        }
    }
}

/// Draws one dot for each workspace, wider for the one in view.
fn draw_dots(canvas: &mut Canvas, content: &PanelContent, button: Rect) {
    let mut x = button.x + BUTTON_PADDING;
    for index in 0..content.workspace_count {
        let is_active = index == content.active_workspace;
        let (width, color) = if is_active {
            (PILL_WIDTH, Color::WHITE)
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
        let texture = self.picture.get(content, |content| draw(content, &places, painter));
        scene.picture(&texture, whole, 1.0);
        scene.target(places.activities, Target::Activities);
        scene.target(places.clock, Target::Clock);
        scene.target(places.system, Target::SystemMenu);
        scene.target(whole, Target::Surface);
        places
    }
}

/// Returns where a menu below a panel button goes, kept on the screen.
pub fn menu_rect(button: Rect, size: Size, screen_width: f32) -> Rect {
    const MARGIN: f32 = 8.0;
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
        assert_eq!(clock_text(&time), "Mar 7  2:05 PM");
    }
}
