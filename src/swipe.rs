//! Fingers that move workspaces, the overview and pages of applications along with them.

use rmutter::SwipeAxis;

/// Slower fingers leave the view at the closest stop.
const MIN_SPEED_STEPS: f32 = 0.8;

/// What fingers move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moved {
    Workspaces,
    Pages,
    Overview,
}

/// A view that follows fingers between its first and last stop.
#[derive(Clone, Copy, Debug)]
pub struct SwipeState {
    pub axis: SwipeAxis,
    pub moved: Moved,
    start: f32,
    last: f32,
    position: f32,
}

impl SwipeState {
    pub fn new(axis: SwipeAxis, moved: Moved, start: f32, last: f32) -> Self {
        Self {
            axis,
            moved,
            start,
            last,
            position: start,
        }
    }

    /// Moves the view and returns where it is, which is never beyond the ends.
    pub fn follow(&mut self, steps: f32) -> f32 {
        self.position = (self.position + steps).clamp(0.0, self.last);
        self.position
    }

    /// Returns the stop to go to after the fingers left, or after the swipe was cancelled without a speed.
    pub fn stop(&self, speed: Option<f32>) -> f32 {
        let stop = match speed {
            None => self.start,
            Some(speed) if speed >= MIN_SPEED_STEPS => self.position.ceil(),
            Some(speed) if speed <= -MIN_SPEED_STEPS => self.position.floor(),
            Some(_) => self.position.round(),
        };
        stop.clamp(0.0, self.last).round()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moved(start: f32, steps: f32) -> SwipeState {
        let mut swipe = SwipeState::new(SwipeAxis::Horizontal, Moved::Workspaces, start, 2.0);
        swipe.follow(steps);
        swipe
    }

    #[test]
    fn slow_fingers_leave_the_view_at_the_closest_stop() {
        assert_eq!(moved(0.0, 0.4).stop(Some(0.0)), 0.0);
        assert_eq!(moved(0.0, 0.6).stop(Some(0.0)), 1.0);
        assert_eq!(moved(1.0, -0.6).stop(Some(0.1)), 0.0);
    }

    #[test]
    fn a_flick_goes_on_in_its_direction() {
        assert_eq!(moved(0.0, 0.2).stop(Some(3.0)), 1.0);
        assert_eq!(moved(1.0, -0.2).stop(Some(-3.0)), 0.0);
        // Pulling back before letting go changes the mind.
        assert_eq!(moved(0.0, 0.7).stop(Some(-3.0)), 0.0);
    }

    #[test]
    fn long_swipes_pass_several_stops_but_not_the_ends() {
        assert_eq!(moved(0.0, 1.8).stop(Some(0.0)), 2.0);
        assert_eq!(moved(1.0, 7.0).stop(Some(5.0)), 2.0);
        assert_eq!(moved(1.0, -7.0).stop(Some(-5.0)), 0.0);
    }

    #[test]
    fn a_cancelled_swipe_changes_nothing() {
        assert_eq!(moved(1.0, 0.9).stop(None), 1.0);
    }
}
