//! Collects what is on the screen and what reacts to the pointer there.

use rmutter::{Actor, Texture, WindowId};
use rtk::{Point, Rect};

use crate::targets::{Target, Targets};

/// Things are added front to back.
#[derive(Default)]
pub struct Scene {
    pub actors: Vec<Actor>,
    pub targets: Targets,
}

impl Scene {
    pub fn picture(&mut self, texture: &Texture, rect: Rect, opacity: f32) {
        self.actors.push(Actor::faded(texture, rect, opacity));
    }

    pub fn window(&mut self, id: WindowId, rect: Rect) {
        self.faded_window(id, rect, 1.0);
    }

    pub fn faded_window(&mut self, id: WindowId, rect: Rect, opacity: f32) {
        self.actors.push(Actor::Window { id, rect, opacity });
    }

    /// Moves everything, such as to where another screen starts.
    pub fn moved(mut self, by: Point) -> Self {
        for actor in &mut self.actors {
            let (Actor::Texture { rect, .. } | Actor::Window { rect, .. }) = actor;
            *rect = rect.translated(by.x, by.y);
        }
        self.targets = self.targets.moved(by);
        self
    }

    /// Puts another scene behind this one.
    pub fn append(&mut self, mut other: Scene) {
        self.actors.append(&mut other.actors);
        self.targets.append(other.targets);
    }

    pub fn target(&mut self, rect: Rect, target: Target) {
        self.targets.add(rect, target);
    }
}
