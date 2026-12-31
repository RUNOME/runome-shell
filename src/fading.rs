//! Lets menus and questions appear and go softly.

use std::time::{Duration, Instant};

use rlibadwaita::{Animation, Easing};
use rmutter::Actor;
use rtk::{Point, Rect};

use crate::scene::Scene;

const FADE_TIME: Duration = Duration::from_millis(150);

/// What was drawn last, so that it can still be seen while it goes.
struct Drawn<K> {
    key: K,
    actors: Vec<Actor>,
    /// The screen it is on.
    screen: Rect,
    /// Where it comes from and goes to, seen from its place.
    origin: Point,
}

/// Shows one thing at a time, which has a new key whenever it opens as something else.
pub struct Fading<K> {
    drawn: Option<Drawn<K>>,
    openness: Animation,
}

impl<K> Default for Fading<K> {
    fn default() -> Self {
        Self {
            drawn: None,
            openness: Animation::resting_at(0.0, FADE_TIME, Easing::OutCubic),
        }
    }
}

impl<K: PartialEq> Fading<K> {
    /// Adds what is open to a scene, which can be used at once although it still moves.
    pub fn show(&mut self, key: K, content: Scene, (screen, origin): (Rect, Point), now: Instant, scene: &mut Scene) {
        let is_same = self.drawn.as_ref().is_some_and(|drawn| drawn.key == key);
        if !is_same {
            self.openness.jump_to(0.0);
        }
        self.openness.animate_to(1.0, now);
        let actors = self.at_openness(&content.actors, origin, now);
        self.drawn = Some(Drawn {
            key,
            actors: content.actors,
            screen,
            origin,
        });
        scene.append(Scene {
            actors,
            targets: content.targets,
        });
    }

    /// Adds what was closed on a screen until it is gone, which cannot be used anymore.
    pub fn show_leaving(&mut self, screen: Rect, now: Instant, scene: &mut Scene) {
        if self.drawn.as_ref().is_none_or(|drawn| drawn.screen != screen) {
            return;
        }
        self.openness.animate_to(0.0, now);
        if !self.openness.is_running(now) {
            self.drawn = None;
            return;
        }
        if let Some(drawn) = &self.drawn {
            let actors = self.at_openness(&drawn.actors, drawn.origin, now);
            scene.append(Scene {
                actors,
                ..Scene::default()
            });
        }
    }

    /// Lets everything vanish at once.
    pub fn forget(&mut self) {
        self.drawn = None;
        self.openness.jump_to(0.0);
    }

    pub fn openness(&self, now: Instant) -> f32 {
        self.openness.value(now)
    }

    pub fn is_animating(&self, now: Instant) -> bool {
        self.openness.is_running(now)
    }

    fn at_openness(&self, actors: &[Actor], origin: Point, now: Instant) -> Vec<Actor> {
        let openness = self.openness.value(now);
        let way = 1.0 - openness;
        let mut actors = actors.to_vec();
        for actor in &mut actors {
            let (Actor::Texture { rect, opacity, .. } | Actor::Window { rect, opacity, .. }) = actor;
            *rect = rect.translated(origin.x * way, origin.y * way);
            *opacity *= openness;
        }
        actors
    }
}

#[cfg(test)]
mod tests {
    use rmutter::Texture;
    use rtk::{Canvas, Size};

    use super::*;
    use crate::targets::Target;

    const SCREEN: Rect = Rect::new(0.0, 0.0, 100.0, 100.0);
    const PLACE: Rect = Rect::new(10.0, 20.0, 30.0, 40.0);
    const ABOVE: Point = Point::new(0.0, -6.0);

    fn menu() -> Scene {
        let mut scene = Scene::default();
        let texture = Texture::new(&Canvas::new(Size::new(1.0, 1.0), 1.0));
        scene.picture(&texture, PLACE, 1.0);
        scene.target(PLACE, Target::Surface);
        scene
    }

    fn look(scene: &Scene) -> Option<(Rect, f32)> {
        scene.actors.first().map(|actor| match actor {
            Actor::Texture { rect, opacity, .. } | Actor::Window { rect, opacity, .. } => (*rect, *opacity),
        })
    }

    fn shown(fading: &mut Fading<u8>, key: u8, now: Instant) -> Scene {
        let mut scene = Scene::default();
        fading.show(key, menu(), (SCREEN, ABOVE), now, &mut scene);
        scene
    }

    fn leaving(fading: &mut Fading<u8>, screen: Rect, now: Instant) -> Scene {
        let mut scene = Scene::default();
        fading.show_leaving(screen, now, &mut scene);
        scene
    }

    #[test]
    fn a_menu_comes_from_its_origin_and_ends_at_its_place() {
        let (mut fading, start) = (Fading::default(), Instant::now());
        let first = shown(&mut fading, 1, start);
        assert_eq!(look(&first), Some((PLACE.translated(0.0, -6.0), 0.0)));
        assert_eq!(first.targets.at(PLACE.center()), Some(Target::Surface));
        let last = shown(&mut fading, 1, start + FADE_TIME);
        assert_eq!(look(&last), Some((PLACE, 1.0)));
    }

    #[test]
    fn a_closed_menu_is_seen_for_a_moment_but_cannot_be_used() {
        let (mut fading, start) = (Fading::default(), Instant::now());
        shown(&mut fading, 1, start);
        let closed = start + FADE_TIME;
        let first = leaving(&mut fading, SCREEN, closed);
        assert_eq!(look(&first), Some((PLACE, 1.0)));
        assert_eq!(first.targets.at(PLACE.center()), None);
        assert_eq!(look(&leaving(&mut fading, SCREEN, closed + FADE_TIME)), None);
        assert!(!fading.is_animating(closed + FADE_TIME));
    }

    #[test]
    fn a_closed_menu_only_leaves_on_its_own_screen() {
        let (mut fading, start) = (Fading::default(), Instant::now());
        shown(&mut fading, 1, start);
        let other = SCREEN.translated(100.0, 0.0);
        assert_eq!(look(&leaving(&mut fading, other, start + FADE_TIME)), None);
        assert!(look(&leaving(&mut fading, SCREEN, start + FADE_TIME)).is_some());
    }

    #[test]
    fn another_menu_starts_from_the_beginning() {
        let (mut fading, start) = (Fading::default(), Instant::now());
        shown(&mut fading, 1, start);
        let second = shown(&mut fading, 2, start + FADE_TIME);
        assert_eq!(look(&second).map(|(_, opacity)| opacity), Some(0.0));
    }
}
