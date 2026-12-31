//! Draws messages, both alone at the top of the screen and in the list next to the calendar.

use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
};

use jiff::{Timestamp, Unit};
use rlibadwaita::Palette;
use rmutter::Texture;
use rtk::{Align, Canvas, Color, Rect, Size, TextStyle, Weight, apps::AppSystem};

use super::{Notification, Tray, Urgency};
use crate::{
    layout::PANEL_HEIGHT,
    painter::{Cached, Look, Painter, TEXT_SIZE},
    scene::Scene,
    targets::Target,
};

const BANNER_WIDTH: f32 = 513.0;
/// Space between the panel and the message below it.
const BANNER_TOP: f32 = 4.0;
const BANNER_MARGIN: f32 = 8.0;
const LIST_SPACING: f32 = 12.0;
/// How many lines of an open message are shown.
const OPEN_BODY_LINES: usize = 6;
const PADDING: f32 = 13.0;
const RADIUS: f32 = 16.0;
const ROUND_BUTTON_SIZE: f32 = 28.0;

#[derive(Clone, Debug, PartialEq)]
struct CardContent {
    look: Look,
    /// A new version of the message arrived at another time.
    arrived: Timestamp,
    age: String,
    hovered: Option<Target>,
    form: CardForm,
}

/// How much of a message is shown.
#[derive(Clone, Copy, Debug, PartialEq)]
struct CardForm {
    width: f32,
    is_open: bool,
    is_banner: bool,
}

/// The names of the pictures that belong to a message.
struct Icons<'a> {
    /// The small symbol next to the name of the program.
    header: Vec<Cow<'a, str>>,
    /// The picture beside the text, for messages without a picture of their own.
    body: Option<&'a str>,
}

struct CardLayout {
    size: Size,
    /// The picture beside the text.
    picture: Option<Rect>,
    symbol: Rect,
    header: Rect,
    close: Rect,
    /// The arrow that opens a message in the list, if there is more to see.
    expand: Option<Rect>,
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
    /// The messages in the list that are shown with all their text and buttons.
    open: HashSet<u32>,
    shadow: Cached<(Look, Size)>,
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

fn icons<'a>(notification: &'a Notification, app_icon: Option<&'a str>) -> Icons<'a> {
    const FALLBACK_SYMBOL: &str = "dialog-information-symbolic";
    let own = Some(notification.icon.as_str()).filter(|name| !name.is_empty());
    let mut header = Vec::new();
    for name in app_icon.into_iter().chain(own) {
        if !name.ends_with("-symbolic") {
            header.push(Cow::Owned(format!("{name}-symbolic")));
        }
        header.push(Cow::Borrowed(name));
    }
    header.push(Cow::Borrowed(FALLBACK_SYMBOL));
    Icons {
        header,
        // The header shows the icon already unless it belongs to the program.
        body: own.filter(|name| app_icon.is_some_and(|app_icon| app_icon != *name)),
    }
}

fn card_layout(notification: &Notification, has_picture: bool, form: CardForm, painter: &mut Painter) -> CardLayout {
    const HEADER_CENTER: f32 = 24.0;
    const HEADER_HEIGHT: f32 = 20.0;
    const SYMBOL_SIZE: f32 = 16.0;
    const SYMBOL_SPACING: f32 = 6.0;
    const PICTURE_SIZE: f32 = 48.0;
    const PICTURE_TOP: f32 = 46.0;
    const PICTURE_SPACING: f32 = 12.0;
    const TITLE_TOP: f32 = 46.0;
    const TITLE_HEIGHT: f32 = 24.0;
    const BOTTOM: f32 = 13.0;
    const ROUND_BUTTON_RIGHT: f32 = 10.0;
    const ROUND_BUTTON_DISTANCE: f32 = 37.0;
    const BUTTON_MARGIN: f32 = 11.0;
    const BUTTON_TOP: f32 = 8.0;
    const BUTTON_HEIGHT: f32 = 31.0;
    const BUTTON_SPACING: f32 = 6.0;
    let width = form.width;
    let picture = has_picture.then(|| Rect::new(PADDING, PICTURE_TOP, PICTURE_SIZE, PICTURE_SIZE));
    let text_x = picture.map_or(PADDING, |picture| picture.right() + PICTURE_SPACING);
    let text_width = width - text_x - PADDING;
    let title = Rect::new(text_x, TITLE_TOP, text_width, TITLE_HEIGHT);
    let style = body_style(painter);
    let mut body_height = |lines: usize| {
        if notification.body.is_empty() {
            return 0.0;
        }
        painter
            .text
            .paragraph_height(&notification.body, style, text_width, lines)
    };
    let (closed_height, open_height) = (body_height(1), body_height(OPEN_BODY_LINES));
    let button_count = notification.buttons().count();
    let has_more = open_height > closed_height || button_count > 0;
    let (body_height, body_lines) = if form.is_open {
        (open_height, OPEN_BODY_LINES)
    } else {
        (closed_height, 1)
    };
    let body = Rect::new(text_x, title.bottom(), text_width, body_height);
    let content_bottom = body.bottom().max(picture.map_or(0.0, |picture| picture.bottom()));
    let shown_buttons = if form.is_open { button_count } else { 0 };
    let row_width = width - BUTTON_MARGIN * 2.0;
    let button_width = (row_width + BUTTON_SPACING) / shown_buttons.max(1) as f32 - BUTTON_SPACING;
    let buttons: Vec<Rect> = (0..shown_buttons)
        .map(|index| {
            let x = BUTTON_MARGIN + index as f32 * (button_width + BUTTON_SPACING);
            Rect::new(x, content_bottom + BUTTON_TOP, button_width, BUTTON_HEIGHT)
        })
        .collect();
    let height = match buttons.first() {
        Some(button) => button.bottom() + BUTTON_MARGIN,
        None => content_bottom + BOTTOM,
    };
    let close_x = width - ROUND_BUTTON_RIGHT - ROUND_BUTTON_SIZE;
    let round = |x: f32| {
        let y = HEADER_CENTER - ROUND_BUTTON_SIZE / 2.0;
        Rect::new(x, y, ROUND_BUTTON_SIZE, ROUND_BUTTON_SIZE)
    };
    let expand = (has_more && !form.is_banner).then(|| round(close_x - ROUND_BUTTON_DISTANCE));
    let header_x = PADDING + SYMBOL_SIZE + SYMBOL_SPACING;
    let header_end = expand.map_or(close_x, |expand| expand.x) - SYMBOL_SPACING;
    CardLayout {
        size: Size::new(width, height),
        picture,
        symbol: Rect::new(PADDING, HEADER_CENTER - SYMBOL_SIZE / 2.0, SYMBOL_SIZE, SYMBOL_SIZE),
        header: Rect::new(
            header_x,
            HEADER_CENTER - HEADER_HEIGHT / 2.0,
            header_end - header_x,
            HEADER_HEIGHT,
        ),
        close: round(close_x),
        expand,
        title,
        body,
        body_lines,
        buttons,
    }
}

fn draw_picture(
    canvas: &mut Canvas,
    notification: &Notification,
    icon: Option<&str>,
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
        None => painter.icon(canvas, icon.as_slice(), rect),
    }
}

/// Draws the symbol and the name of the program with the age of the message.
fn draw_header(
    canvas: &mut Canvas,
    notification: &Notification,
    age: &str,
    (icons, places): (&Icons, &CardLayout),
    painter: &mut Painter,
) {
    const AGE_SPACING: f32 = 7.0;
    const AGE_TEXT_SIZE: f32 = 12.0;
    const TEXT_SHARE: f32 = 0.55;
    let palette = painter.palette();
    let color = card_color(&palette).mix(palette.text, TEXT_SHARE);
    painter.first_symbol(canvas, &icons.header, places.symbol, color);
    let name_style = TextStyle::new(TEXT_SIZE, color).weight(Weight::Bold);
    let name = notification.app_name.trim();
    let name_width = match name {
        "" => 0.0,
        name => painter.text.measure(name, name_style).width.ceil() + AGE_SPACING,
    };
    painter.text.draw(canvas, name, places.header, name_style);
    let age_x = places.header.x + name_width.min(places.header.width);
    let age_place = Rect {
        x: age_x,
        width: places.header.right() - age_x,
        ..places.header
    };
    painter
        .text
        .draw(canvas, age, age_place, TextStyle::new(AGE_TEXT_SIZE, color));
}

/// Returns the color of a message, which stands out from the menu behind the list.
fn card_color(palette: &Palette) -> Color {
    const TEXT_SHARE: f32 = 0.15;
    palette.popover.mix(palette.text, TEXT_SHARE)
}

fn draw_card(
    notification: &Notification,
    icons: &Icons,
    content: &CardContent,
    places: &CardLayout,
    painter: &mut Painter,
) -> Texture {
    const HOVERED_SHARE: f32 = 0.04;
    const BUTTON_SHARE: f32 = 0.15;
    const HOVERED_BUTTON_SHARE: f32 = 0.25;
    const BUTTON_RADIUS: f32 = 9.0;
    const SYMBOL_SIZE: f32 = 14.0;
    let palette = painter.palette();
    let color = card_color(&palette);
    let mut canvas = painter.canvas(places.size);
    let is_hovered = content.hovered == Some(Target::Notification(notification.id));
    let shown_color = if is_hovered && !content.form.is_banner {
        color.mix(palette.text, HOVERED_SHARE)
    } else {
        color
    };
    canvas.fill_rounded(Rect::from_size(places.size), RADIUS, shown_color);
    draw_header(&mut canvas, notification, &content.age, (icons, places), painter);
    if let Some(place) = places.picture {
        draw_picture(&mut canvas, notification, icons.body, place, painter);
    }
    let style = body_style(painter);
    painter.text.draw(
        &mut canvas,
        &notification.title,
        places.title,
        style.weight(Weight::Bold),
    );
    painter
        .text
        .draw_paragraph(&mut canvas, &notification.body, places.body, style, places.body_lines);

    let button_color = |target: Target| {
        let share = if content.hovered == Some(target) {
            HOVERED_BUTTON_SHARE
        } else {
            BUTTON_SHARE
        };
        color.mix(palette.text, share)
    };
    let expand_symbol = if content.form.is_open {
        "pan-up-symbolic"
    } else {
        "pan-down-symbolic"
    };
    let round_buttons = [
        (
            Some(places.close),
            "window-close-symbolic",
            Target::CloseNotification(notification.id),
        ),
        (
            places.expand,
            expand_symbol,
            Target::ExpandNotification(notification.id),
        ),
    ];
    for (place, symbol, target) in round_buttons {
        let Some(place) = place else {
            continue;
        };
        canvas.fill_circle(place.center(), ROUND_BUTTON_SIZE / 2.0, button_color(target));
        let symbol_place = Rect::centered_at(place.center(), Size::new(SYMBOL_SIZE, SYMBOL_SIZE));
        painter.symbol(&mut canvas, symbol, symbol_place, palette.text);
    }
    for (index, (action, rect)) in notification.buttons().zip(&places.buttons).enumerate() {
        let target = Target::NotificationAction {
            id: notification.id,
            index,
        };
        canvas.fill_rounded(*rect, BUTTON_RADIUS, button_color(target));
        let style = style.weight(Weight::Bold).align(Align::Center);
        painter.text.draw(&mut canvas, &action.label, *rect, style);
    }
    Texture::new(&canvas)
}

impl Cards {
    /// Forgets the messages that are gone.
    pub fn keep(&mut self, tray: &Tray) {
        self.pictures.retain(|(id, _), _| tray.find(*id).is_some());
        self.open.retain(|id| tray.find(*id).is_some());
    }

    /// Shows all of a message in the list, or only its beginning again.
    pub fn toggle(&mut self, id: u32) {
        if !self.open.remove(&id) {
            self.open.insert(id);
        }
    }

    pub fn is_open(&self, id: u32) -> bool {
        self.open.contains(&id)
    }

    /// Returns the picture of a message with the places of its parts.
    fn paint(
        &mut self,
        notification: &Notification,
        apps: &AppSystem,
        (form, hovered): (CardForm, Option<Target>),
        painter: &mut Painter,
    ) -> (Texture, CardLayout) {
        let id = notification.id;
        let app = notification.app_id.as_deref().and_then(|app_id| apps.of_window(app_id));
        let app_icon = app.map(|index| apps.apps()[index].icon.as_str());
        let icons = icons(notification, app_icon);
        let has_picture = notification.image.is_some() || icons.body.is_some();
        let places = card_layout(notification, has_picture, form, painter);
        let content = CardContent {
            look: painter.look,
            arrived: notification.arrived,
            age: age(notification.arrived, Timestamp::now()),
            hovered: hovered.filter(|target| target.notification() == Some(id)),
            form,
        };
        let cache = self.pictures.entry((id, form.is_banner)).or_default();
        let texture = cache.get(content, |content| {
            draw_card(notification, &icons, content, &places, painter)
        });
        (texture, places)
    }

    fn add_targets(notification: &Notification, places: &CardLayout, rect: Rect, scene: &mut Scene) {
        let id = notification.id;
        scene.target(places.close.translated(rect.x, rect.y), Target::CloseNotification(id));
        if let Some(expand) = places.expand {
            scene.target(expand.translated(rect.x, rect.y), Target::ExpandNotification(id));
        }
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
        const SHADOW_SIZE: f32 = 6.0;
        const SHADOW_OPACITY: f32 = 0.05;
        const SHADOW_STEPS: u8 = 3;
        let width = BANNER_WIDTH.min(screen.width - BANNER_MARGIN * 2.0);
        let is_hovered = hovered.and_then(Target::notification) == Some(notification.id);
        let form = CardForm {
            width,
            is_open: is_hovered || notification.urgency == Urgency::Critical,
            is_banner: true,
        };
        let (texture, places) = self.paint(notification, apps, (form, hovered), painter);
        let hidden = (1.0 - progress) * places.size.height;
        let rect = Rect::new(
            ((screen.width - width) / 2.0).round(),
            PANEL_HEIGHT + BANNER_TOP - hidden,
            places.size.width,
            places.size.height,
        );
        scene.picture(&texture, rect, progress);
        let shadow_place = rect.inset(-SHADOW_SIZE);
        let shadow = self.shadow.get((painter.look, shadow_place.size()), |(_, size)| {
            let mut canvas = painter.canvas(*size);
            for step in 0..SHADOW_STEPS {
                let inset = SHADOW_SIZE * f32::from(step) / f32::from(SHADOW_STEPS);
                let ring = Rect::from_size(*size).inset(inset);
                canvas.fill_rounded(
                    ring,
                    RADIUS + SHADOW_SIZE - inset,
                    Color::BLACK.with_opacity(SHADOW_OPACITY),
                );
            }
            Texture::new(&canvas)
        });
        scene.picture(&shadow, shadow_place, progress);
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
            let form = CardForm {
                width: area.width,
                is_open: self.is_open(notification.id),
                is_banner: false,
            };
            let (texture, places) = self.paint(notification, apps, (form, hovered), painter);
            if y + places.size.height > area.bottom() {
                break;
            }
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
