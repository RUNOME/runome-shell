//! Draws the login screen.

use jiff::ZonedDateTime;
use rmutter::Texture;
use rtk::{Align, Point, Rect, Size, TextStyle, Weight, icons::decode_bitmap};

use super::{
    POWER_BUTTONS,
    conversation::{Conversation, Stage},
};
use crate::{
    painter::{Cached, Look, Painter, TEXT_SIZE},
    panel::{ClockStyle, clock_text},
    prompt::{PROMPT_SIZE, Prompt, draw_avatar, draw_prompt},
    scene::Scene,
    targets::Target,
};

const ROW_SIZE: Size = Size::new(360.0, 68.0);
const ROW_RADIUS: f32 = 16.0;
const ROW_AVATAR: f32 = 44.0;
const ROW_PADDING: f32 = 12.0;
/// More accounts than this scroll with the selection.
const MAX_ROWS: usize = 6;
const MESSAGE_HEIGHT: f32 = 40.0;
const OTHER_NAME: &str = "Not Listed?";
const EDGE_GAP: f32 = 20.0;
const BUTTON_SIZE: f32 = 40.0;
const BUTTON_GAP: f32 = 10.0;
const SYMBOL_SIZE: f32 = 16.0;
const CLOCK_SIZE: Size = Size::new(300.0, 40.0);
const DESKTOP_SIZE: Size = Size::new(220.0, 40.0);
const DESKTOP_RADIUS: f32 = 12.0;

/// What is around the login itself.
pub struct Around<'a> {
    pub screen: Size,
    pub clock: &'a ZonedDateTime,
    pub hovered: Option<Target>,
    pub is_desktop_list_open: bool,
    pub is_caps_lock_on: bool,
}

/// The rows of the accounts that are shown, with the place of the first one.
#[derive(Clone, Debug, PartialEq)]
struct AccountRows {
    look: Look,
    names: Vec<String>,
    first: usize,
    selected: usize,
    hovered: Option<usize>,
    message: String,
}

/// Rows of names of which one can be marked.
#[derive(Clone, Debug, PartialEq)]
struct DesktopRows {
    look: Look,
    names: Vec<String>,
    chosen: Option<usize>,
    hovered: Option<usize>,
}

/// The name of the desktop, which has letters for a dark background.
const LOGO: &[u8] = include_bytes!("../../data/logo.png");
const LOGO_SIZE: Size = Size::new(195.0, 27.0);
const LOGO_BOTTOM_GAP: f32 = 48.0;

#[derive(Default)]
pub struct Pictures {
    logo: Cached<Look>,
    clock: Cached<(Look, String)>,
    accounts: Cached<AccountRows>,
    prompt: Cached<Prompt>,
    desktop: Cached<DesktopRows>,
    desktops: Cached<DesktopRows>,
    back: Cached<(Look, bool)>,
    power: [Cached<(Look, bool)>; POWER_BUTTONS.len()],
}

/// Returns the first row to show so that the selected one is visible.
fn first_row(selected: usize, count: usize) -> usize {
    let last_start = count.saturating_sub(MAX_ROWS);
    selected.saturating_sub(MAX_ROWS / 2).min(last_start)
}

impl Pictures {
    pub fn paint(
        &mut self,
        conversation: &Conversation,
        around: &Around<'_>,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        self.paint_corners(conversation, around, painter, scene);
        self.paint_logo(around.screen, painter, scene);
        match conversation.stage {
            Stage::Choosing => self.paint_accounts(conversation, around, painter, scene),
            Stage::Done => {}
            // Nothing is known before the first message of the manager.
            Stage::Waiting if conversation.title().is_empty() => {}
            _ => self.paint_prompt(conversation, around, painter, scene),
        }
    }

    fn paint_logo(&mut self, screen: Size, painter: &Painter, scene: &mut Scene) {
        let texture = self.logo.get(painter.look, |_| {
            let mut canvas = painter.canvas(LOGO_SIZE);
            if let Some(logo) = decode_bitmap(LOGO) {
                canvas.draw_picture(&logo, Rect::from_size(LOGO_SIZE));
            }
            Texture::new(&canvas)
        });
        let left = ((screen.width - LOGO_SIZE.width) / 2.0).round();
        let top = screen.height - LOGO_BOTTOM_GAP - LOGO_SIZE.height;
        scene.picture(&texture, Rect::new(left, top, LOGO_SIZE.width, LOGO_SIZE.height), 1.0);
    }

    fn paint_corners(
        &mut self,
        conversation: &Conversation,
        around: &Around<'_>,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        let screen = around.screen;
        let time = self.clock.get(
            (painter.look, clock_text(around.clock, ClockStyle::default())),
            |(_, time)| {
                let mut canvas = painter.canvas(CLOCK_SIZE);
                let ink = painter.dark_palette().text;
                let style = TextStyle::new(TEXT_SIZE, ink).weight(Weight::Bold).align(Align::Center);
                painter.text.draw(&mut canvas, time, Rect::from_size(CLOCK_SIZE), style);
                Texture::new(&canvas)
            },
        );
        let clock_x = ((screen.width - CLOCK_SIZE.width) / 2.0).round();
        let clock = Rect::new(clock_x, EDGE_GAP, CLOCK_SIZE.width, CLOCK_SIZE.height);
        scene.picture(&time, clock, 1.0);

        let mut x = screen.width - EDGE_GAP;
        for ((action, symbol), cache) in POWER_BUTTONS.into_iter().zip(&mut self.power) {
            x -= BUTTON_SIZE;
            let rect = Rect::new(x, EDGE_GAP, BUTTON_SIZE, BUTTON_SIZE);
            let target = Target::GreeterPower(action);
            let is_lit = around.hovered == Some(target);
            let texture = cache.get((painter.look, is_lit), |_| draw_round_button(symbol, is_lit, painter));
            scene.picture(&texture, rect, 1.0);
            scene.target(rect, target);
            x -= BUTTON_GAP;
        }
        self.paint_desktops(conversation, around, painter, scene);
    }

    /// Draws the button with the chosen desktop and the list over it.
    fn paint_desktops(
        &mut self,
        conversation: &Conversation,
        around: &Around<'_>,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        let Some(chosen) = conversation.desktops.get(conversation.desktop) else {
            return;
        };
        let screen = around.screen;
        let button = Rect::new(
            screen.width - EDGE_GAP - DESKTOP_SIZE.width,
            screen.height - EDGE_GAP - DESKTOP_SIZE.height,
            DESKTOP_SIZE.width,
            DESKTOP_SIZE.height,
        );
        let content = DesktopRows {
            look: painter.look,
            names: vec![chosen.name.clone()],
            chosen: None,
            hovered: (around.hovered == Some(Target::GreeterDesktops)).then_some(0),
        };
        let texture = self.desktop.get(content, |content| draw_desktops(content, painter));
        scene.picture(&texture, button, 1.0);
        scene.target(button, Target::GreeterDesktops);
        if !around.is_desktop_list_open {
            return;
        }
        let hovered = |place| around.hovered == Some(Target::GreeterDesktop(place));
        let count = conversation.desktops.len();
        let content = DesktopRows {
            look: painter.look,
            names: conversation
                .desktops
                .iter()
                .map(|desktop| desktop.name.clone())
                .collect(),
            chosen: Some(conversation.desktop),
            hovered: (0..count).find(|place| hovered(*place)),
        };
        let height = DESKTOP_SIZE.height * count as f32;
        let list = Rect::new(button.x, button.y - BUTTON_GAP - height, button.width, height);
        let texture = self.desktops.get(content, |content| draw_desktops(content, painter));
        scene.picture(&texture, list, 1.0);
        for place in 0..count {
            let y = list.y + place as f32 * DESKTOP_SIZE.height;
            let row = Rect::new(list.x, y, list.width, DESKTOP_SIZE.height);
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
        let names = conversation.accounts.iter().map(|account| account.full_name.clone());
        let names: Vec<String> = names.chain([OTHER_NAME.to_owned()]).collect();
        let first = first_row(conversation.selected, names.len());
        let shown: Vec<String> = names.into_iter().skip(first).take(MAX_ROWS).collect();
        let count = shown.len();
        let hovered = |place: &usize| around.hovered == Some(Target::GreeterAccount(*place));
        let content = AccountRows {
            look: painter.look,
            names: shown,
            first,
            selected: conversation.selected,
            hovered: (first..first + count).find(hovered),
            message: conversation.message.clone(),
        };
        let size = Size::new(ROW_SIZE.width, ROW_SIZE.height * count as f32 + MESSAGE_HEIGHT);
        let center = Point::new(
            (around.screen.width / 2.0).round(),
            (around.screen.height / 2.0).round(),
        );
        let rect = Rect::centered_at(center, size);
        let texture = self
            .accounts
            .get(content, |content| draw_accounts(content, size, painter));
        scene.picture(&texture, rect, 1.0);
        for index in 0..count {
            let y = rect.y + index as f32 * ROW_SIZE.height;
            let row = Rect::new(rect.x, y, ROW_SIZE.width, ROW_SIZE.height);
            scene.target(row, Target::GreeterAccount(first + index));
        }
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
        let content = Prompt {
            look: painter.look,
            title: conversation.title(),
            hint,
            entered,
            message,
        };
        let center = Point::new(
            (around.screen.width / 2.0).round(),
            (around.screen.height / 2.0).round(),
        );
        let rect = Rect::centered_at(center, PROMPT_SIZE);
        let texture = self.prompt.get(content, |content| draw_prompt(content, painter));
        if !conversation.accounts.is_empty() {
            let is_lit = around.hovered == Some(Target::GreeterBack);
            let symbol = "go-previous-symbolic";
            let back = self
                .back
                .get((painter.look, is_lit), |_| draw_round_button(symbol, is_lit, painter));
            let place = Rect::new(rect.x, rect.y, BUTTON_SIZE, BUTTON_SIZE);
            scene.picture(&back, place, 1.0);
            scene.target(place, Target::GreeterBack);
        }
        scene.picture(&texture, rect, 1.0);
    }
}

fn draw_round_button(symbol: &str, is_lit: bool, painter: &mut Painter) -> Texture {
    let palette = painter.dark_palette();
    let size = Size::new(BUTTON_SIZE, BUTTON_SIZE);
    let mut canvas = painter.canvas(size);
    let center = Rect::from_size(size).center();
    let color = if is_lit { palette.control_hover } else { palette.control };
    canvas.fill_circle(center, BUTTON_SIZE / 2.0, color);
    let place = Rect::centered_at(center, Size::new(SYMBOL_SIZE, SYMBOL_SIZE));
    painter.symbol(&mut canvas, symbol, place, palette.text);
    Texture::new(&canvas)
}

fn draw_accounts(content: &AccountRows, size: Size, painter: &mut Painter) -> Texture {
    let palette = painter.dark_palette();
    let mut canvas = painter.canvas(size);
    for (index, name) in content.names.iter().enumerate() {
        let place = content.first + index;
        let row = Rect::new(0.0, index as f32 * ROW_SIZE.height, ROW_SIZE.width, ROW_SIZE.height);
        if place == content.selected {
            canvas.fill_rounded(row.inset(2.0), ROW_RADIUS, palette.control_hover);
        } else if content.hovered == Some(place) {
            canvas.fill_rounded(row.inset(2.0), ROW_RADIUS, palette.control);
        }
        let avatar = Point::new(row.x + ROW_PADDING + ROW_AVATAR / 2.0, row.center().y);
        draw_avatar(&mut canvas, painter, avatar, ROW_AVATAR);
        let text_x = row.x + ROW_PADDING * 2.0 + ROW_AVATAR;
        let text = Rect::new(text_x, row.y, row.right() - text_x - ROW_PADDING, row.height);
        let style = TextStyle::new(TEXT_SIZE, palette.text).weight(Weight::Bold);
        painter.text.draw(&mut canvas, name, text, style);
    }
    let message = Rect::new(0.0, size.height - MESSAGE_HEIGHT, size.width, MESSAGE_HEIGHT);
    let style = TextStyle::new(TEXT_SIZE, palette.text).align(Align::Center);
    painter.text.draw(&mut canvas, &content.message, message, style);
    Texture::new(&canvas)
}

fn draw_desktops(content: &DesktopRows, painter: &mut Painter) -> Texture {
    let palette = painter.dark_palette();
    let size = Size::new(DESKTOP_SIZE.width, DESKTOP_SIZE.height * content.names.len() as f32);
    let mut canvas = painter.canvas(size);
    canvas.fill_rounded(Rect::from_size(size), DESKTOP_RADIUS, palette.popover);
    for (place, name) in content.names.iter().enumerate() {
        let row = Rect::new(0.0, place as f32 * DESKTOP_SIZE.height, size.width, DESKTOP_SIZE.height);
        if content.hovered == Some(place) {
            canvas.fill_rounded(row, DESKTOP_RADIUS, palette.control);
        }
        let inside = Rect::new(row.x + ROW_PADDING, row.y, row.width - ROW_PADDING * 2.0, row.height);
        let (text, end) = inside.split_left(inside.width - SYMBOL_SIZE);
        painter
            .text
            .draw(&mut canvas, name, text, TextStyle::new(TEXT_SIZE, palette.text));
        let symbol = match content.chosen {
            None => Some("pan-up-symbolic"),
            Some(chosen) if chosen == place => Some("object-select-symbolic"),
            Some(_) => None,
        };
        let mark = Rect::centered_at(end.center(), Size::new(SYMBOL_SIZE, SYMBOL_SIZE));
        if let Some(symbol) = symbol {
            painter.symbol(&mut canvas, symbol, mark, palette.text);
        }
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
                let first = first_row(selected, count);
                let shown = first..(first + MAX_ROWS).min(count);
                assert!(shown.contains(&selected), "{selected} of {count}");
                assert!(shown.len() == count.min(MAX_ROWS), "{selected} of {count}");
            }
        }
    }
}
