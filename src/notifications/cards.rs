//! Draws messages, both alone at the top of the screen and in the list next to the calendar.

use std::collections::HashMap;

use jiff::{Timestamp, Unit};
use rmutter::Texture;
use rtk::{Align, Canvas, Rect, Size, TextStyle, Weight};

use super::{Notification, Tray};
use crate::{
    app_system::AppSystem,
    layout::PANEL_HEIGHT,
    painter::{Cached, Look, Painter, SMALL_TEXT_SIZE, TEXT_SIZE},
    scene::Scene,
    targets::Target,
};

const BANNER_WIDTH: f32 = 420.0;
const BANNER_MARGIN: f32 = 8.0;
const BANNER_BODY_LINES: usize = 4;
const LIST_BODY_LINES: usize = 2;
const LIST_SPACING: f32 = 8.0;
const PADDING: f32 = 12.0;
const RADIUS: f32 = 16.0;
const ICON_SIZE: f32 = 40.0;
const HEADER_HEIGHT: f32 = 20.0;
const TITLE_HEIGHT: f32 = 22.0;
const CLOSE_SIZE: f32 = 24.0;
const CLOSE_SYMBOL_SIZE: f32 = 12.0;
const BUTTON_HEIGHT: f32 = 34.0;
const BUTTON_SPACING: f32 = 8.0;
const FALLBACK_ICON: &str = "dialog-information";

#[derive(Clone, Debug, PartialEq)]
struct CardContent {
    look: Look,
    /// A new version of the message arrived at another time.
    arrived: Timestamp,
    age: String,
    hovered: Option<Target>,
    is_banner: bool,
}

struct CardLayout {
    size: Size,
    icon: Rect,
    header: Rect,
    close: Rect,
    title: Rect,
    body: Rect,
    body_lines: usize,
    buttons: Vec<Rect>,
}

/// Which messages of the list are in view.
#[derive(Default)]
pub struct ListView {
    first: usize,
}

impl ListView {
    pub fn scroll(&mut self, is_down: bool, count: usize) {
        self.first = if is_down {
            (self.first + 1).min(count.saturating_sub(1))
        } else {
            self.first.saturating_sub(1)
        };
    }

    pub fn reset(&mut self) {
        self.first = 0;
    }
}

#[derive(Default)]
pub struct Cards {
    pictures: HashMap<(u32, bool), Cached<CardContent>>,
}

/// Describes how long ago a message came.
fn age(arrived: Timestamp, now: Timestamp) -> String {
    const MINUTES_PER_HOUR: i64 = 60;
    const HOURS_PER_DAY: i64 = 24;
    let minutes = now
        .since((Unit::Minute, arrived))
        .map_or(0, |span| span.get_minutes())
        .max(0);
    let hours = minutes / MINUTES_PER_HOUR;
    match (minutes, hours) {
        (0, _) => "Just now".to_owned(),
        (_, 0) => format!("{minutes} min ago"),
        (_, 1) => "1 hour ago".to_owned(),
        (_, 2..HOURS_PER_DAY) => format!("{hours} hours ago"),
        _ => format!("{} d ago", hours / HOURS_PER_DAY),
    }
}

fn body_style(painter: &Painter) -> TextStyle {
    TextStyle::new(TEXT_SIZE, painter.palette().text)
}

fn card_layout(notification: &Notification, width: f32, body_lines: usize, painter: &mut Painter) -> CardLayout {
    let icon = Rect::new(PADDING, PADDING, ICON_SIZE, ICON_SIZE);
    let text_x = icon.right() + PADDING;
    let text_width = width - text_x - PADDING;
    let header = Rect::new(text_x, PADDING, text_width - CLOSE_SIZE, HEADER_HEIGHT);
    let title = Rect::new(text_x, header.bottom(), text_width, TITLE_HEIGHT);
    let body_height = if notification.body.is_empty() {
        0.0
    } else {
        let style = body_style(painter);
        painter
            .text
            .paragraph_height(&notification.body, style, text_width, body_lines)
    };
    let body = Rect::new(text_x, title.bottom(), text_width, body_height);
    let content_bottom = body.bottom().max(icon.bottom());
    let count = notification.buttons().count();
    let row_width = width - PADDING * 2.0;
    let button_width = (row_width + BUTTON_SPACING) / count.max(1) as f32 - BUTTON_SPACING;
    let buttons: Vec<Rect> = (0..count)
        .map(|index| {
            let x = PADDING + index as f32 * (button_width + BUTTON_SPACING);
            Rect::new(x, content_bottom + PADDING, button_width, BUTTON_HEIGHT)
        })
        .collect();
    let bottom = buttons.first().map_or(content_bottom, Rect::bottom);
    CardLayout {
        size: Size::new(width, bottom + PADDING),
        icon,
        header,
        close: Rect::new(width - PADDING - CLOSE_SIZE, PADDING - 2.0, CLOSE_SIZE, CLOSE_SIZE),
        title,
        body,
        body_lines,
        buttons,
    }
}

fn draw_icon(
    canvas: &mut Canvas,
    notification: &Notification,
    app_icon: Option<&str>,
    rect: Rect,
    painter: &mut Painter,
) {
    match &notification.image {
        Some(image) => {
            // The longer side fills the place, so pictures keep their shape.
            let (width, height) = (image.width() as f32, image.height() as f32);
            let factor = rect.width / width.max(height);
            let size = Size::new(width * factor, height * factor);
            canvas.draw_picture(image, Rect::centered_at(rect.center(), size));
        }
        None => {
            let mut names = vec![notification.icon.as_str()];
            names.extend(app_icon);
            names.push(FALLBACK_ICON);
            painter.icon(canvas, &names, rect);
        }
    }
}

fn draw_card(
    notification: &Notification,
    app_icon: Option<&str>,
    content: &CardContent,
    places: &CardLayout,
    painter: &mut Painter,
) -> Texture {
    let palette = painter.palette();
    let whole = Rect::from_size(places.size);
    let mut canvas = if content.is_banner {
        painter.popover(places.size, RADIUS)
    } else {
        let mut canvas = painter.canvas(places.size);
        canvas.fill_rounded(whole, RADIUS, palette.control);
        canvas
    };
    if content.hovered == Some(Target::Notification(notification.id)) {
        canvas.fill_rounded(whole, RADIUS, palette.control);
    }
    draw_icon(&mut canvas, notification, app_icon, places.icon, painter);
    let header = format!("{}  {}", notification.app_name, content.age);
    let small = TextStyle::new(SMALL_TEXT_SIZE, palette.dim_text);
    painter.text.draw(&mut canvas, header.trim(), places.header, small);
    let title_style = body_style(painter).weight(Weight::Bold);
    painter
        .text
        .draw(&mut canvas, &notification.title, places.title, title_style);
    let style = body_style(painter);
    painter
        .text
        .draw_paragraph(&mut canvas, &notification.body, places.body, style, places.body_lines);

    let is_close_hovered = content.hovered == Some(Target::CloseNotification(notification.id));
    if is_close_hovered {
        canvas.fill_rounded(places.close, CLOSE_SIZE / 2.0, palette.control_hover);
    }
    let close = Rect::centered_at(places.close.center(), Size::new(CLOSE_SYMBOL_SIZE, CLOSE_SYMBOL_SIZE));
    painter.symbol(&mut canvas, "window-close-symbolic", close, palette.text);

    for (index, (action, rect)) in notification.buttons().zip(&places.buttons).enumerate() {
        let target = Target::NotificationAction {
            id: notification.id,
            index,
        };
        let color = if content.hovered == Some(target) {
            palette.control_hover
        } else {
            palette.control
        };
        canvas.fill_rounded(*rect, BUTTON_HEIGHT / 2.0, color);
        let style = body_style(painter).weight(Weight::Bold).align(Align::Center);
        painter.text.draw(&mut canvas, &action.label, *rect, style);
    }
    Texture::new(&canvas)
}

impl Cards {
    /// Forgets the pictures of messages that are gone.
    pub fn keep(&mut self, tray: &Tray) {
        self.pictures.retain(|(id, _), _| tray.find(*id).is_some());
    }

    fn picture(
        &mut self,
        notification: &Notification,
        apps: &AppSystem,
        places: &CardLayout,
        hovered: Option<Target>,
        is_banner: bool,
        painter: &mut Painter,
    ) -> Texture {
        let id = notification.id;
        let is_ours = |target: &Target| {
            matches!(target, Target::Notification(other) | Target::CloseNotification(other) if *other == id)
                || matches!(target, Target::NotificationAction { id: other, .. } if *other == id)
        };
        let content = CardContent {
            look: painter.look,
            arrived: notification.arrived,
            age: age(notification.arrived, Timestamp::now()),
            hovered: hovered.filter(is_ours),
            is_banner,
        };
        let app = notification.app_id.as_deref().and_then(|app_id| apps.of_window(app_id));
        let app_icon = app.map(|index| apps.apps()[index].icon.as_str());
        self.pictures
            .entry((id, is_banner))
            .or_default()
            .get(content, |content| {
                draw_card(notification, app_icon, content, places, painter)
            })
    }

    fn add_targets(notification: &Notification, places: &CardLayout, rect: Rect, scene: &mut Scene) {
        let id = notification.id;
        scene.target(places.close.translated(rect.x, rect.y), Target::CloseNotification(id));
        for (index, button) in places.buttons.iter().enumerate() {
            let target = Target::NotificationAction { id, index };
            scene.target(button.translated(rect.x, rect.y), target);
        }
        scene.target(rect, Target::Notification(id));
    }

    /// Shows one message below the panel, moved up by the part that has not slid in yet.
    pub fn paint_banner(
        &mut self,
        (notification, progress): (&Notification, f32),
        apps: &AppSystem,
        (screen, hovered): (Size, Option<Target>),
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        let width = BANNER_WIDTH.min(screen.width - BANNER_MARGIN * 2.0);
        let places = card_layout(notification, width, BANNER_BODY_LINES, painter);
        let texture = self.picture(notification, apps, &places, hovered, true, painter);
        let hidden = (1.0 - progress) * places.size.height;
        let rect = Rect::new(
            ((screen.width - width) / 2.0).round(),
            PANEL_HEIGHT + BANNER_MARGIN - hidden,
            places.size.width,
            places.size.height,
        );
        scene.picture(&texture, rect, progress);
        Self::add_targets(notification, &places, rect, scene);
    }

    /// Shows as many messages as fit into an area.
    pub fn paint_list(
        &mut self,
        (tray, view): (&Tray, &ListView),
        apps: &AppSystem,
        (area, hovered): (Rect, Option<Target>),
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        let mut y = area.y;
        let count = tray.notifications().len();
        for notification in tray
            .notifications()
            .iter()
            .skip(view.first.min(count.saturating_sub(1)))
        {
            let places = card_layout(notification, area.width, LIST_BODY_LINES, painter);
            if y + places.size.height > area.bottom() {
                break;
            }
            let texture = self.picture(notification, apps, &places, hovered, false, painter);
            let rect = Rect::new(area.x, y.round(), places.size.width, places.size.height);
            scene.picture(&texture, rect, 1.0);
            Self::add_targets(notification, &places, rect, scene);
            y = rect.bottom() + LIST_SPACING;
        }
    }
}

#[cfg(test)]
mod tests {
    use jiff::ToSpan;

    use super::*;

    #[test]
    fn ages_use_the_largest_unit() {
        let now = Timestamp::UNIX_EPOCH + 100.hours();
        let after = |span: jiff::Span| age(now - span, now);
        assert_eq!(after(30.seconds()), "Just now");
        assert_eq!(after(59.minutes()), "59 min ago");
        assert_eq!(after(90.minutes()), "1 hour ago");
        assert_eq!(after(23.hours()), "23 hours ago");
        assert_eq!(after(50.hours()), "2 d ago");
        assert_eq!(age(now + 5.minutes(), now), "Just now");
    }

    #[test]
    fn the_list_stops_at_its_ends() {
        let mut view = ListView::default();
        view.scroll(false, 2);
        assert_eq!(view.first, 0);
        view.scroll(true, 2);
        view.scroll(true, 2);
        assert_eq!(view.first, 1);
        view.scroll(true, 0);
        assert_eq!(view.first, 0);
    }
}
