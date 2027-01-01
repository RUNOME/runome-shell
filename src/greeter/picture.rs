//! Draws the login screen.

use std::fs;

use rmutter::Texture;
use rtk::{Align, Point, Rect, Size, TextStyle, Weight};

use super::conversation::{Conversation, Stage};
use crate::{
    layout::PANEL_HEIGHT,
    painter::{Cached, Look, Painter, TEXT_SIZE},
    portraits::{Portrait, Portraits},
    prompt::{Prompt, PromptPicture, draw_avatar, draw_round_button, focus_color},
    scene::Scene,
    targets::Target,
};

const ROW_SIZE: Size = Size::new(352.0, 82.0);
const ROW_SPACING: f32 = 12.0;
const ROW_STEP: f32 = ROW_SIZE.height + ROW_SPACING;
const ROW_RADIUS: f32 = 16.0;
const ROW_AVATAR: f32 = 64.0;
const ROW_PADDING: f32 = 9.0;
const ROW_TEXT_X: f32 = 91.0;
const ROW_TEXT_SIZE: f32 = 20.0;
const MAX_ROWS: usize = 6;
const OTHER_NAME: &str = "Not listed?";
const OTHER_HEIGHT: f32 = 44.0;
const OTHER_PADDING: f32 = 10.0;
const OTHER_RADIUS: f32 = 8.0;
/// What the message below the accounts takes.
const MESSAGE_HEIGHT: f32 = 58.0;
/// The logo of the system is a wide picture in the middle of a square.
const LOGO_SIZE: f32 = 256.0;
/// A logo without a name next to it.
const SMALL_LOGO_SIZE: f32 = 72.0;
/// From the middle of the logo to the lower edge of the screen.
const LOGO_BOTTOM: f32 = 86.0;
const SYSTEM_FILE: &str = "/etc/os-release";
const EDGE_GAP: f32 = 32.0;
const BUTTON_SIZE: f32 = 48.0;
const BUTTON_GAP: f32 = 16.0;
/// Between a button and the menu over it.
const MENU_GAP: f32 = 7.0;
const MENU_PADDING: f32 = 8.0;
const MENU_RADIUS: f32 = 16.0;
const DESKTOP_ROW: Size = Size::new(240.0, 36.0);
const DESKTOP_RADIUS: f32 = 9.0;
const SYMBOL_SIZE: f32 = 16.0;

/// What is around the login itself.
pub struct Around<'a> {
    /// The whole screen.
    pub screen: Size,
    /// The part that the keyboard on the screen leaves free.
    pub room: Size,
    pub hovered: Option<Target>,
    pub portraits: &'a Portraits,
    pub is_desktop_list_open: bool,
    pub is_caps_lock_on: bool,
    /// What to say about a login that happens on its own.
    pub timed_login: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
struct Row {
    name: String,
    portrait: Option<Portrait>,
}

/// The rows of the accounts that are shown, with the place of the first one.
#[derive(Clone, Debug, PartialEq)]
struct AccountRows {
    look: Look,
    rows: Vec<Row>,
    first: usize,
    /// The place after the last account stands for other names.
    other: usize,
    selected: usize,
    hovered: Option<usize>,
    message: String,
}

#[derive(Clone, Debug, PartialEq)]
struct DesktopRows {
    look: Look,
    names: Vec<String>,
    chosen: usize,
    hovered: Option<usize>,
}

pub struct Pictures {
    accounts: Cached<AccountRows>,
    prompt: PromptPicture,
    desktops: Cached<DesktopRows>,
    gear: Cached<(Look, bool)>,
    assistance: Cached<(Look, bool)>,
    logo: Cached<Look>,
    /// The name of the logo of this system.
    logo_name: Option<String>,
}

/// Returns the first row to show so that the selected one is visible.
fn first_row(selected: usize, count: usize, shown: usize) -> usize {
    let last_start = count.saturating_sub(shown);
    selected.saturating_sub(shown / 2).min(last_start)
}

/// Returns how many accounts fit between the bar and the logo.
fn fitting_rows(room: Size) -> usize {
    let others = PANEL_HEIGHT + OTHER_HEIGHT + MESSAGE_HEIGHT + LOGO_BOTTOM;
    let fitting = ((room.height - others) / ROW_STEP).max(1.0) as usize;
    fitting.min(MAX_ROWS)
}

fn logo_name(system: &str) -> Option<String> {
    let value = system.lines().find_map(|line| line.strip_prefix("LOGO="))?;
    Some(value.trim_matches(['"', '\'']).to_owned()).filter(|name| !name.is_empty())
}

/// Returns where the round button with a number from the right corner is.
fn corner_button(screen: Size, number: usize) -> Rect {
    let step = BUTTON_SIZE + BUTTON_GAP;
    Rect::new(
        screen.width - EDGE_GAP - BUTTON_SIZE - number as f32 * step,
        screen.height - EDGE_GAP - BUTTON_SIZE,
        BUTTON_SIZE,
        BUTTON_SIZE,
    )
}

/// Returns where a menu over the button for assistance goes.
pub fn place_over_assistance(screen: Size, size: Size) -> Rect {
    let button = corner_button(screen, 0);
    Rect::new(
        screen.width - MENU_GAP - size.width,
        button.y - MENU_GAP - size.height,
        size.width,
        size.height,
    )
}

impl Pictures {
    pub fn new() -> Self {
        let system = fs::read_to_string(SYSTEM_FILE).unwrap_or_default();
        Self {
            accounts: Cached::default(),
            prompt: PromptPicture::default(),
            desktops: Cached::default(),
            gear: Cached::default(),
            assistance: Cached::default(),
            logo: Cached::default(),
            logo_name: logo_name(&system),
        }
    }

    pub fn paint(
        &mut self,
        conversation: &Conversation,
        around: &Around<'_>,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        if conversation.can_choose_desktop() {
            self.paint_desktops(conversation, around, painter, scene);
        }
        let place = corner_button(around.screen, 0);
        let is_lit = around.hovered == Some(Target::GreeterAssistance);
        let button = self.assistance.get((painter.look, is_lit), |_| {
            draw_corner_button("preferences-desktop-accessibility-symbolic", is_lit, painter)
        });
        scene.picture(&button, place, 1.0);
        scene.target(place, Target::GreeterAssistance);
        match conversation.stage {
            Stage::Choosing => self.paint_accounts(conversation, around, painter, scene),
            Stage::Done => {}
            // Nothing is known before the first message of the manager.
            Stage::Waiting if conversation.title().is_empty() => {}
            _ => self.paint_prompt(conversation, around, painter, scene),
        }
        self.paint_logo(around, painter, scene);
    }

    fn paint_logo(&mut self, around: &Around<'_>, painter: &mut Painter, scene: &mut Scene) {
        // The logo would stand behind the password while there is a keyboard on the screen.
        let Some(name) = self.logo_name.as_ref().filter(|_| around.room == around.screen) else {
            return;
        };
        let size = Size::new(LOGO_SIZE, LOGO_SIZE);
        let texture = self.logo.get(painter.look, |look| {
            let mut canvas = painter.canvas(size);
            let size_px = |size: f32| (size * look.scale).round() as u32;
            let center = Rect::from_size(size).center();
            let with_name = painter.icons.icon(&format!("{name}-text-dark"), size_px(LOGO_SIZE));
            if let Some(picture) = with_name {
                canvas.draw_picture(&picture, Rect::from_size(size));
            } else if let Some(picture) = painter.icons.icon(name, size_px(SMALL_LOGO_SIZE)) {
                let place = Rect::centered_at(center, Size::new(SMALL_LOGO_SIZE, SMALL_LOGO_SIZE));
                canvas.draw_picture(&picture, place);
            }
            Texture::new(&canvas)
        });
        let center = Point::new((around.screen.width / 2.0).round(), around.screen.height - LOGO_BOTTOM);
        scene.picture(&texture, Rect::centered_at(center, size), 1.0);
    }

    /// Draws the button for the desktop and the list over it.
    fn paint_desktops(
        &mut self,
        conversation: &Conversation,
        around: &Around<'_>,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        let button = corner_button(around.screen, 1);
        let is_lit = around.is_desktop_list_open || around.hovered == Some(Target::GreeterDesktops);
        let texture = self.gear.get((painter.look, is_lit), |_| {
            draw_corner_button("emblem-system-symbolic", is_lit, painter)
        });
        scene.picture(&texture, button, 1.0);
        scene.target(button, Target::GreeterDesktops);
        if !around.is_desktop_list_open {
            return;
        }
        let names = conversation.desktops.iter().map(|desktop| desktop.name.clone());
        let names: Vec<String> = names.collect();
        let count = names.len();
        let content = DesktopRows {
            look: painter.look,
            names,
            chosen: conversation.desktop,
            hovered: (0..count).find(|place| around.hovered == Some(Target::GreeterDesktop(*place))),
        };
        let size = Size::new(
            DESKTOP_ROW.width + MENU_PADDING * 2.0,
            DESKTOP_ROW.height * count as f32 + MENU_PADDING * 2.0,
        );
        let list = Rect::new(
            button.right() - size.width,
            button.y - MENU_GAP - size.height,
            size.width,
            size.height,
        );
        let texture = self
            .desktops
            .get(content, |content| draw_desktops(content, size, painter));
        scene.picture(&texture, list, 1.0);
        for place in 0..count {
            let row = desktop_row(place).translated(list.x, list.y);
            scene.target(row, Target::GreeterDesktop(place));
        }
    }

    fn paint_accounts(
        &mut self,
        conversation: &Conversation,
        around: &Around<'_>,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        let other = conversation.accounts.len();
        let shown = fitting_rows(around.room).min(other);
        let first = first_row(conversation.selected, other, shown);
        let accounts = conversation.accounts.iter().skip(first).take(shown);
        let rows = accounts.map(|account| Row {
            name: account.full_name.clone(),
            portrait: around.portraits.get(&account.name).cloned(),
        });
        let hovered = |place: &usize| around.hovered == Some(Target::GreeterAccount(*place));
        let notice = || around.timed_login.clone().unwrap_or_default();
        let content = AccountRows {
            look: painter.look,
            rows: rows.collect(),
            first,
            other,
            selected: conversation.selected,
            hovered: (first..=other).find(hovered),
            message: Some(conversation.message.clone())
                .filter(|message| !message.is_empty())
                .unwrap_or_else(notice),
        };
        let list_height = shown as f32 * ROW_STEP - ROW_SPACING;
        let size = Size::new(ROW_SIZE.width, list_height + OTHER_HEIGHT + MESSAGE_HEIGHT);
        let center = Point::new((around.room.width / 2.0).round(), (around.room.height / 2.0).round());
        let rect = Rect::centered_at(center, size);
        for index in 0..shown {
            let row = account_row(index).translated(rect.x, rect.y);
            scene.target(row, Target::GreeterAccount(first + index));
        }
        let other_row = other_place(list_height, painter).translated(rect.x, rect.y);
        scene.target(other_row, Target::GreeterAccount(other));
        let texture = self
            .accounts
            .get(content, |content| draw_accounts(content, size, painter));
        scene.picture(&texture, rect, 1.0);
    }

    fn paint_prompt(
        &mut self,
        conversation: &Conversation,
        around: &Around<'_>,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        let (hint, entered) = conversation.field();
        let message = match (conversation.message.is_empty(), around.is_caps_lock_on) {
            (true, true) => "Caps Lock is on".to_owned(),
            _ => conversation.message.clone(),
        };
        let account = conversation.known_account();
        let content = Prompt {
            look: painter.look,
            portrait: account.and_then(|account| around.portraits.get(&account.name).cloned()),
            title: conversation.title(),
            hint,
            entered,
            message,
            is_asking: conversation.is_asking(),
            is_secret: conversation.is_secret(),
            can_go_back: !conversation.accounts.is_empty(),
            hovered: around.hovered,
        };
        self.prompt.paint(content, around.room, painter, scene);
    }
}

fn draw_corner_button(symbol: &str, is_lit: bool, painter: &mut Painter) -> Texture {
    let size = Size::new(BUTTON_SIZE, BUTTON_SIZE);
    let mut canvas = painter.canvas(size);
    draw_round_button(&mut canvas, painter, Rect::from_size(size), symbol, is_lit);
    Texture::new(&canvas)
}

/// Returns where a row is inside of the list of accounts.
fn account_row(index: usize) -> Rect {
    Rect::new(0.0, index as f32 * ROW_STEP, ROW_SIZE.width, ROW_SIZE.height)
}

fn other_style(painter: &Painter) -> TextStyle {
    TextStyle::new(TEXT_SIZE, painter.dark_palette().text).weight(Weight::Bold)
}

/// Returns where the button for other names is below the list of accounts.
fn other_place(list_height: f32, painter: &mut Painter) -> Rect {
    const MARGIN: f32 = 6.0;
    let style = other_style(painter);
    let width = painter.text.measure(OTHER_NAME, style).width.ceil() + OTHER_PADDING * 2.0;
    Rect::new(0.0, list_height + MARGIN, width, OTHER_HEIGHT - MARGIN * 2.0)
}

/// Returns where a row is inside of the list of desktops.
fn desktop_row(place: usize) -> Rect {
    let y = MENU_PADDING + place as f32 * DESKTOP_ROW.height;
    Rect::new(MENU_PADDING, y, DESKTOP_ROW.width, DESKTOP_ROW.height)
}

fn draw_accounts(content: &AccountRows, size: Size, painter: &mut Painter) -> Texture {
    const FOCUS_SHARE: f32 = 0.12;
    const FOCUS_WIDTH: f32 = 2.0;
    let palette = painter.dark_palette();
    let mut canvas = painter.canvas(size);
    for (index, account) in content.rows.iter().enumerate() {
        let place = content.first + index;
        let row = account_row(index);
        let is_hovered = content.hovered == Some(place);
        let color = if is_hovered {
            palette.card.mix(palette.text, FOCUS_SHARE)
        } else {
            palette.card
        };
        canvas.fill_rounded(row, ROW_RADIUS, color);
        if place == content.selected {
            canvas.fill_rounded(row, ROW_RADIUS, palette.accent.with_opacity(FOCUS_SHARE));
            canvas.stroke_rounded(row, ROW_RADIUS, FOCUS_WIDTH, focus_color(&palette));
        }
        let avatar = Point::new(row.x + ROW_PADDING + ROW_AVATAR / 2.0, row.center().y);
        draw_avatar(&mut canvas, painter, avatar, ROW_AVATAR, account.portrait.as_ref());
        let text = Rect::new(ROW_TEXT_X, row.y, row.right() - ROW_TEXT_X - ROW_PADDING, row.height);
        let style = TextStyle::new(ROW_TEXT_SIZE, palette.text).weight(Weight::Bold);
        painter.text.draw(&mut canvas, &account.name, text, style);
    }
    let list_height = content.rows.len() as f32 * ROW_STEP - ROW_SPACING;
    let other = other_place(list_height, painter);
    if content.hovered == Some(content.other) {
        canvas.fill_rounded(other, OTHER_RADIUS, palette.control);
    }
    if content.selected == content.other {
        canvas.stroke_rounded(other, OTHER_RADIUS, FOCUS_WIDTH, focus_color(&palette));
    }
    let other_text = Rect::new(other.x + OTHER_PADDING, other.y, other.width, other.height);
    let style = other_style(painter);
    painter.text.draw(&mut canvas, OTHER_NAME, other_text, style);
    let message = Rect::new(0.0, size.height - MESSAGE_HEIGHT, size.width, MESSAGE_HEIGHT);
    let style = TextStyle::new(TEXT_SIZE, palette.text).align(Align::Center);
    painter.text.draw(&mut canvas, &content.message, message, style);
    Texture::new(&canvas)
}

fn draw_desktops(content: &DesktopRows, size: Size, painter: &mut Painter) -> Texture {
    let palette = painter.palette();
    let mut canvas = painter.popover(size, MENU_RADIUS);
    for (place, name) in content.names.iter().enumerate() {
        let row = desktop_row(place);
        if content.hovered == Some(place) {
            canvas.fill_rounded(row, DESKTOP_RADIUS, palette.control);
        }
        let inside = Rect::new(row.x + MENU_PADDING, row.y, row.width - MENU_PADDING * 2.0, row.height);
        let (mark, text) = inside.split_left(SYMBOL_SIZE + MENU_PADDING);
        if content.chosen == place {
            let center = Point::new(mark.x + SYMBOL_SIZE / 2.0, mark.center().y);
            let symbol = Rect::centered_at(center, Size::new(SYMBOL_SIZE, SYMBOL_SIZE));
            painter.symbol(&mut canvas, "object-select-symbolic", symbol, palette.text);
        }
        let style = TextStyle::new(TEXT_SIZE, palette.text);
        painter.text.draw(&mut canvas, name, text, style);
    }
    Texture::new(&canvas)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_selected_account_is_always_shown() {
        for count in 1..20 {
            for selected in 0..count {
                let first = first_row(selected, count, MAX_ROWS);
                let shown = first..(first + MAX_ROWS).min(count);
                assert!(shown.contains(&selected), "{selected} of {count}");
                assert!(shown.len() == count.min(MAX_ROWS), "{selected} of {count}");
            }
        }
    }

    #[test]
    fn small_screens_show_fewer_accounts() {
        assert_eq!(fitting_rows(Size::new(1920.0, 1080.0)), MAX_ROWS);
        assert_eq!(fitting_rows(Size::new(1280.0, 600.0)), 4);
        assert_eq!(fitting_rows(Size::new(800.0, 200.0)), 1);
    }

    #[test]
    fn the_system_names_its_logo() {
        assert_eq!(
            logo_name("ID=arch\nLOGO=archlinux-logo\n").as_deref(),
            Some("archlinux-logo")
        );
        assert_eq!(
            logo_name("LOGO=\"fedora-logo-icon\"").as_deref(),
            Some("fedora-logo-icon")
        );
        assert_eq!(logo_name("ID=other\nLOGO=\n"), None);
    }
}
