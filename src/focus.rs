//! Finds the part of the desktop the keyboard goes to next.

use std::cmp::Ordering;

use rtk::{Point, Rect};

use crate::targets::{Target, Targets};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Next,
    Previous,
    Left,
    Right,
    Up,
    Down,
}

/// Returns the parts the keyboard can go to, without those that something else covers.
fn reachable(targets: &Targets, is_wanted: impl Fn(Target) -> bool) -> Vec<(Rect, Target)> {
    let is_free = |(rect, target): &(Rect, Target)| targets.at(rect.center()) == Some(*target);
    let wanted = targets.all().iter().filter(|(_, target)| is_wanted(*target));
    let mut found: Vec<(Rect, Target)> = wanted.filter(|part| is_free(part)).copied().collect();
    let place = |rect: &Rect| (rect.center().y.round() as i32, rect.x.round() as i32);
    found.sort_by_key(|(rect, _)| place(rect));
    found
}

/// How good a part is as the next one, where a smaller value is better.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
struct Distance {
    /// Whether the way to the left or right leads to another row.
    leaves_row: bool,
    length: f32,
}

/// Returns how far a part lies in a direction, or nothing when it is not there.
fn distance(from: Rect, to: Rect, way: Way) -> Option<Distance> {
    // A part that is a little aside but close comes before one straight ahead that is far away.
    const GAP_WEIGHT: f32 = 3.0;
    // Among parts that are equally close, the one whose middle is closest wins.
    const MIDDLE_WEIGHT: f32 = 0.1;
    let (start, end): (Point, Point) = (from.center(), to.center());
    let (right, down) = (end.x - start.x, end.y - start.y);
    let gap_right = right.abs() - (from.width + to.width) / 2.0;
    let gap_down = down.abs() - (from.height + to.height) / 2.0;
    let (ahead, aside, gap) = match way {
        Way::Left => (-right, down, gap_down),
        Way::Right => (right, down, gap_down),
        Way::Up => (-down, right, gap_right),
        Way::Down => (down, right, gap_right),
        Way::Next | Way::Previous => return None,
    };
    (ahead >= 1.0).then(|| Distance {
        leaves_row: matches!(way, Way::Left | Way::Right) && gap >= 0.0,
        length: ahead + gap.max(0.0) * GAP_WEIGHT + aside.abs() * MIDDLE_WEIGHT,
    })
}

/// Returns the part after the current one in a direction, or a first one when there is no current one.
pub fn next(
    targets: &Targets,
    current: Option<Target>,
    way: Way,
    is_wanted: impl Fn(Target) -> bool,
) -> Option<Target> {
    let parts = reachable(targets, is_wanted);
    let number = current.and_then(|current| parts.iter().position(|(_, target)| *target == current));
    let Some(number) = number else {
        let part = if way == Way::Previous {
            parts.last()
        } else {
            parts.first()
        };
        return part.map(|(_, target)| *target);
    };
    let number = match way {
        Way::Next => (number + 1) % parts.len(),
        Way::Previous => (number + parts.len() - 1) % parts.len(),
        _ => {
            let (from, _) = parts[number];
            let in_way = parts
                .iter()
                .filter_map(|(rect, target)| Some((distance(from, *rect, way)?, *target)));
            let closest = in_way.min_by(|(one, _), (other, _)| one.partial_cmp(other).unwrap_or(Ordering::Equal));
            return closest.map(|(_, target)| target);
        }
    };
    Some(parts[number].1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A grid of applications with three in the first row and two in the second.
    fn grid() -> Targets {
        let mut targets = Targets::default();
        for (number, (column, row)) in [(0, 0), (1, 0), (2, 0), (0, 1), (1, 1)].into_iter().enumerate() {
            let corner = Point::new(column as f32 * 100.0, row as f32 * 100.0);
            targets.add(Rect::new(corner.x, corner.y, 80.0, 80.0), Target::App(number));
        }
        targets.add(Rect::new(0.0, 0.0, 300.0, 200.0), Target::Surface);
        targets
    }

    fn step(from: Option<usize>, way: Way) -> Option<Target> {
        next(&grid(), from.map(Target::App), way, |target| {
            matches!(target, Target::App(_))
        })
    }

    #[test]
    fn arrows_go_to_the_closest_part_in_their_direction() {
        assert_eq!(step(None, Way::Down), Some(Target::App(0)));
        assert_eq!(step(Some(0), Way::Right), Some(Target::App(1)));
        assert_eq!(step(Some(1), Way::Down), Some(Target::App(4)));
        assert_eq!(step(Some(2), Way::Down), Some(Target::App(4)));
        assert_eq!(step(Some(3), Way::Up), Some(Target::App(0)));
        assert_eq!(step(Some(2), Way::Right), None);
    }

    #[test]
    fn down_does_not_pass_over_a_wide_part() {
        let mut targets = Targets::default();
        targets.add(Rect::new(300.0, 0.0, 30.0, 30.0), Target::App(0));
        targets.add(Rect::new(0.0, 40.0, 330.0, 30.0), Target::App(1));
        targets.add(Rect::new(180.0, 80.0, 150.0, 30.0), Target::App(2));
        assert_eq!(
            next(&targets, Some(Target::App(0)), Way::Down, |_| true),
            Some(Target::App(1))
        );
        assert_eq!(
            next(&targets, Some(Target::App(1)), Way::Down, |_| true),
            Some(Target::App(2))
        );
    }

    #[test]
    fn left_stays_in_the_row_when_something_is_there() {
        let mut targets = Targets::default();
        targets.add(Rect::new(250.0, 0.0, 80.0, 80.0), Target::App(0));
        targets.add(Rect::new(0.0, 100.0, 100.0, 40.0), Target::App(1));
        targets.add(Rect::new(120.0, 100.0, 480.0, 40.0), Target::App(2));
        let left = next(&targets, Some(Target::App(2)), Way::Left, |_| true);
        assert_eq!(left, Some(Target::App(1)));
    }

    #[test]
    fn tab_goes_around() {
        assert_eq!(step(Some(4), Way::Next), Some(Target::App(0)));
        assert_eq!(step(Some(0), Way::Previous), Some(Target::App(4)));
    }

    #[test]
    fn covered_parts_are_left_out() {
        let mut targets = Targets::default();
        targets.add(Rect::new(0.0, 0.0, 80.0, 80.0), Target::DialogConfirm);
        targets.append(grid());
        let found = next(&targets, None, Way::Next, |target| matches!(target, Target::App(_)));
        assert_eq!(found, Some(Target::App(1)));
    }
}
