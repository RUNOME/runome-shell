//! Shows a new volume or brightness for a moment after a key changed it.

use std::time::{Duration, Instant};

use rlibadwaita::{Animation, Easing};
use rmutter::Texture;
use rtk::{Rect, Size, TextStyle};

use crate::{
    painter::{Cached, Look, Painter},
    scene::Scene,
    system_menu::draw_level,
};

const SHOW_TIME: Duration = Duration::from_millis(1500);
const READING_TIME: Duration = Duration::from_secs(4);
const FADE_TIME: Duration = Duration::from_millis(150);
const POPUP_SIZE: Size = Size::new(240.0, 52.0);
/// A popup without a level only holds its symbol.
const SMALL_SIZE: Size = Size::new(76.0, 52.0);
const TEXT_SIZE: Size = Size::new(450.0, 52.0);
const BOTTOM_MARGIN: f32 = 80.0;

/// What a popup shows next to its symbol.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PopupDetail {
    Nothing,
    Level(f32),
    Text(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LevelContent {
    pub symbol: &'static str,
    pub detail: PopupDetail,
}

impl LevelContent {
    fn size(&self) -> Size {
        match self.detail {
            PopupDetail::Nothing => SMALL_SIZE,
            PopupDetail::Level(_) => POPUP_SIZE,
            PopupDetail::Text(_) => TEXT_SIZE,
        }
    }

    /// Returns how long the popup stays, which is longer if there is something to read.
    fn show_time(&self) -> Duration {
        if matches!(self.detail, PopupDetail::Text(_)) {
            READING_TIME
        } else {
            SHOW_TIME
        }
    }
}

pub struct LevelPopup {
    content: Option<LevelContent>,
    shown_since: Instant,
    fade: Animation,
    picture: Cached<(Look, LevelContent)>,
}

impl LevelPopup {
    pub fn new() -> Self {
        Self {
            content: None,
            shown_since: Instant::now(),
            fade: Animation::resting_at(0.0, FADE_TIME, Easing::OutCubic),
            picture: Cached::default(),
        }
    }

    pub fn show(&mut self, content: LevelContent, now: Instant) {
        self.content = Some(content);
        self.shown_since = now;
        self.fade.animate_to(1.0, now);
    }

    /// Returns what the popup says while it shows.
    pub fn spoken(&self, now: Instant) -> Option<String> {
        self.until_change(now)?;
        match self.content?.detail {
            PopupDetail::Nothing => None,
            PopupDetail::Level(level) => Some(format!("{:.0} percent", level * 100.0)),
            PopupDetail::Text(text) => Some(text.to_owned()),
        }
    }

    pub fn is_animating(&self, now: Instant) -> bool {
        self.fade.is_running(now)
    }

    /// Returns how long the popup stays if no key is pressed.
    pub fn until_change(&self, now: Instant) -> Option<Duration> {
        let content = self.content.filter(|_| self.fade.target() > 0.0)?;
        let shown = now.saturating_duration_since(self.shown_since);
        Some(content.show_time().saturating_sub(shown))
    }

    pub fn paint(&mut self, screen: Size, now: Instant, painter: &mut Painter, scene: &mut Scene) {
        if self.until_change(now).is_some_and(|time| time.is_zero()) {
            self.fade.animate_to(0.0, now);
        }
        let Some(content) = self.content else {
            return;
        };
        let opacity = self.fade.value(now);
        if opacity <= 0.0 && !self.fade.is_running(now) {
            self.content = None;
            return;
        }
        let size = content.size();
        let texture = self
            .picture
            .get((painter.look, content), |(_, content)| draw(content, size, painter));
        let rect = Rect::new(
            ((screen.width - size.width) / 2.0).round(),
            screen.height - BOTTOM_MARGIN - size.height,
            size.width,
            size.height,
        );
        scene.picture(&texture, rect, opacity);
    }
}

fn draw(content: &LevelContent, size: Size, painter: &mut Painter) -> Texture {
    const SYMBOL_SIZE: f32 = 20.0;
    const MARGIN: f32 = 20.0;
    const SPACING: f32 = 14.0;
    const BAR_HEIGHT: f32 = 6.0;
    const TEXT_POINTS: f32 = 14.0;
    let mut canvas = painter.popover(size, size.height / 2.0);
    let middle = size.height / 2.0;
    let symbol_x = if content.detail == PopupDetail::Nothing {
        (size.width - SYMBOL_SIZE) / 2.0
    } else {
        MARGIN
    };
    let symbol = Rect::new(symbol_x, middle - SYMBOL_SIZE / 2.0, SYMBOL_SIZE, SYMBOL_SIZE);
    painter.symbol(&mut canvas, content.symbol, symbol, painter.palette().text);
    let x = symbol.right() + SPACING;
    let width = size.width - MARGIN - x;
    match content.detail {
        PopupDetail::Nothing => {}
        PopupDetail::Level(level) => {
            let bar = Rect::new(x, middle - BAR_HEIGHT / 2.0, width, BAR_HEIGHT);
            draw_level(&mut canvas, painter, bar, level);
        }
        PopupDetail::Text(text) => {
            let style = TextStyle::new(TEXT_POINTS, painter.palette().text);
            painter
                .text
                .draw(&mut canvas, text, Rect::new(x, 0.0, width, size.height), style);
        }
    }
    Texture::new(&canvas)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_press_starts_the_time_again() {
        const MUTED: LevelContent = LevelContent {
            symbol: "audio-volume-muted-symbolic",
            detail: PopupDetail::Nothing,
        };
        let start = Instant::now();
        let mut popup = LevelPopup::new();
        assert_eq!(popup.until_change(start), None);
        popup.show(MUTED, start);
        assert_eq!(popup.until_change(start + SHOW_TIME), Some(Duration::ZERO));
        popup.show(MUTED, start + SHOW_TIME);
        assert_eq!(popup.until_change(start + SHOW_TIME), Some(SHOW_TIME));
    }
}
