//! Shows a new volume or brightness for a moment after a key changed it.

use std::time::{Duration, Instant};

use rlibadwaita::{Animation, Easing};
use rmutter::Texture;
use rtk::{Rect, Size};

use crate::{
    painter::{Cached, Look, Painter},
    scene::Scene,
    system_menu::draw_level,
};

const SHOW_TIME: Duration = Duration::from_millis(1500);
const FADE_TIME: Duration = Duration::from_millis(150);
const POPUP_SIZE: Size = Size::new(240.0, 52.0);
/// A popup without a level only holds its symbol.
const SMALL_SIZE: Size = Size::new(76.0, 52.0);
const BOTTOM_MARGIN: f32 = 80.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LevelContent {
    pub symbol: &'static str,
    pub level: Option<f32>,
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

    pub fn is_animating(&self, now: Instant) -> bool {
        self.fade.is_running(now)
    }

    /// Returns how long the popup stays if no key is pressed.
    pub fn until_change(&self, now: Instant) -> Option<Duration> {
        let is_staying = self.content.is_some() && self.fade.target() > 0.0;
        is_staying.then(|| SHOW_TIME.saturating_sub(now.saturating_duration_since(self.shown_since)))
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
        let size = if content.level.is_some() {
            POPUP_SIZE
        } else {
            SMALL_SIZE
        };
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
    let mut canvas = painter.popover(size, size.height / 2.0);
    let middle = size.height / 2.0;
    let symbol_x = if content.level.is_some() {
        MARGIN
    } else {
        (size.width - SYMBOL_SIZE) / 2.0
    };
    let symbol = Rect::new(symbol_x, middle - SYMBOL_SIZE / 2.0, SYMBOL_SIZE, SYMBOL_SIZE);
    painter.symbol(&mut canvas, content.symbol, symbol, painter.palette().text);
    if let Some(level) = content.level {
        let x = symbol.right() + SPACING;
        let bar = Rect::new(x, middle - BAR_HEIGHT / 2.0, size.width - MARGIN - x, BAR_HEIGHT);
        draw_level(&mut canvas, painter, bar, level);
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
            level: None,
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
