//! Decides which message is on the screen and which ones wait in the list.

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use rlibadwaita::{Animation, Easing};

use super::{Notification, Urgency};

const BANNER_TIME: Duration = Duration::from_secs(5);
const SLIDE_TIME: Duration = Duration::from_millis(200);
const MAX_KEPT: usize = 50;

/// What the desktop does while a message wants to be seen.
#[derive(Clone, Copy, Debug, Default)]
pub struct Surroundings {
    /// The message under the pointer.
    pub hovered: Option<u32>,
    /// Something covers the place for messages.
    pub is_covered: bool,
    /// Only critical messages may appear.
    pub is_quiet: bool,
}

struct Banner {
    id: u32,
    shown_since: Instant,
    is_leaving: bool,
}

pub struct Tray {
    /// Every message that is not closed, newest first.
    notifications: Vec<Notification>,
    banner: Option<Banner>,
    waiting: VecDeque<u32>,
    slide: Animation,
    pub is_do_not_disturb: bool,
    has_unseen: bool,
}

impl Tray {
    pub fn new() -> Self {
        Self {
            notifications: Vec::new(),
            banner: None,
            waiting: VecDeque::new(),
            slide: Animation::resting_at(0.0, SLIDE_TIME, Easing::OutCubic),
            is_do_not_disturb: false,
            has_unseen: false,
        }
    }

    pub fn notifications(&self) -> &[Notification] {
        &self.notifications
    }

    pub fn find(&self, id: u32) -> Option<&Notification> {
        self.notifications.iter().find(|notification| notification.id == id)
    }

    /// Returns the message on the screen and how far it has slid in.
    pub fn banner(&self, now: Instant) -> Option<(&Notification, f32)> {
        let banner = self.banner.as_ref()?;
        Some((self.find(banner.id)?, self.slide.value(now)))
    }

    pub fn is_animating(&self, now: Instant) -> bool {
        self.slide.is_running(now)
    }

    /// Returns whether messages came since the user last opened the list.
    pub fn has_unseen(&self) -> bool {
        self.has_unseen && !self.notifications.is_empty()
    }

    pub fn list_seen(&mut self) {
        self.has_unseen = false;
    }

    /// Adds a message and returns the numbers of old ones that had to go.
    pub fn add(&mut self, notification: Notification, now: Instant) -> Vec<u32> {
        let id = notification.id;
        let is_critical = notification.urgency == Urgency::Critical;
        self.notifications.retain(|other| other.id != id);
        self.notifications.insert(0, notification);
        self.has_unseen = true;
        match &mut self.banner {
            Some(banner) if banner.id == id => {
                banner.shown_since = now;
                banner.is_leaving = false;
                self.slide.animate_to(1.0, now);
            }
            _ => {
                self.waiting.retain(|waiting| *waiting != id);
                if is_critical {
                    self.waiting.push_front(id);
                } else {
                    self.waiting.push_back(id);
                }
            }
        }
        let too_old: Vec<u32> = self.notifications.iter().skip(MAX_KEPT).map(|old| old.id).collect();
        for old in &too_old {
            self.remove(*old);
        }
        too_old
    }

    /// Takes a message away and returns whether it was there.
    pub fn remove(&mut self, id: u32) -> bool {
        let count = self.notifications.len();
        self.notifications.retain(|notification| notification.id != id);
        self.waiting.retain(|waiting| *waiting != id);
        if self.banner.as_ref().is_some_and(|banner| banner.id == id) {
            self.banner = None;
            self.slide.jump_to(0.0);
        }
        self.notifications.len() != count
    }

    /// Shows the next message when it is time and returns the numbers of messages that expired.
    pub fn update(&mut self, now: Instant, around: Surroundings) -> Vec<u32> {
        let mut expired = Vec::new();
        self.end_banner(now, around, &mut expired);
        while self.banner.is_none() {
            let Some(id) = self.waiting.pop_front() else {
                break;
            };
            let Some(notification) = self.find(id) else {
                continue;
            };
            let is_silent = self.is_do_not_disturb || around.is_quiet;
            let may_show = !around.is_covered && (!is_silent || notification.urgency == Urgency::Critical);
            if may_show {
                self.banner = Some(Banner {
                    id,
                    shown_since: now,
                    is_leaving: false,
                });
                self.slide.jump_to(0.0);
                self.slide.animate_to(1.0, now);
            } else if notification.is_transient {
                expired.push(id);
            }
        }
        for id in &expired {
            self.remove(*id);
        }
        expired
    }

    fn end_banner(&mut self, now: Instant, around: Surroundings, expired: &mut Vec<u32>) {
        let Some(banner) = &mut self.banner else {
            return;
        };
        let id = banner.id;
        if around.hovered == Some(id) && !banner.is_leaving {
            banner.shown_since = now;
        }
        let is_over = now.saturating_duration_since(banner.shown_since) >= BANNER_TIME;
        let notification = self.notifications.iter().find(|notification| notification.id == id);
        let is_critical = notification.is_some_and(|notification| notification.urgency == Urgency::Critical);
        let is_transient = notification.is_some_and(|notification| notification.is_transient);
        if is_over && !is_critical && !banner.is_leaving {
            banner.is_leaving = true;
            self.slide.animate_to(0.0, now);
        }
        let is_gone = banner.is_leaving && !self.slide.is_running(now);
        if is_gone || around.is_covered {
            self.banner = None;
            self.slide.jump_to(0.0);
            if is_transient {
                expired.push(id);
            }
        }
    }

    /// Returns how long the message on the screen stays if nothing happens.
    pub fn until_change(&self, now: Instant) -> Option<Duration> {
        let banner = self.banner.as_ref().filter(|banner| !banner.is_leaving)?;
        let is_critical = self.find(banner.id)?.urgency == Urgency::Critical;
        let shown = now.saturating_duration_since(banner.shown_since);
        (!is_critical).then(|| BANNER_TIME.saturating_sub(shown))
    }
}

#[cfg(test)]
mod tests {
    use jiff::Timestamp;

    use super::*;

    const FREE: Surroundings = Surroundings {
        hovered: None,
        is_covered: false,
        is_quiet: false,
    };

    fn message(id: u32, urgency: Urgency) -> Notification {
        Notification {
            id,
            app_name: "Mail".to_owned(),
            app_id: None,
            icon: String::new(),
            image: None,
            title: format!("Message {id}"),
            body: String::new(),
            actions: Vec::new(),
            urgency,
            is_transient: false,
            is_resident: false,
            arrived: Timestamp::UNIX_EPOCH,
        }
    }

    fn shown(tray: &Tray, now: Instant) -> Option<u32> {
        tray.banner(now).map(|(notification, _)| notification.id)
    }

    /// Lets the message on the screen time out and slide away.
    fn wait_for_end(tray: &mut Tray, now: Instant) -> Instant {
        let over = now + BANNER_TIME;
        tray.update(over, FREE);
        let gone = over + SLIDE_TIME;
        tray.update(gone, FREE);
        gone
    }

    #[test]
    fn messages_take_turns_and_stay_in_the_list() {
        let now = Instant::now();
        let mut tray = Tray::new();
        tray.add(message(1, Urgency::Normal), now);
        tray.add(message(2, Urgency::Normal), now);
        tray.update(now, FREE);
        assert_eq!(shown(&tray, now), Some(1));
        let later = wait_for_end(&mut tray, now);
        assert_eq!(shown(&tray, later), Some(2));
        let end = wait_for_end(&mut tray, later);
        assert_eq!(shown(&tray, end), None);
        assert_eq!(tray.notifications().len(), 2);
    }

    #[test]
    fn a_critical_message_waits_for_the_user() {
        let now = Instant::now();
        let mut tray = Tray::new();
        tray.is_do_not_disturb = true;
        tray.add(message(1, Urgency::Normal), now);
        tray.add(message(2, Urgency::Critical), now);
        tray.update(now, FREE);
        let later = wait_for_end(&mut tray, now);
        assert_eq!(shown(&tray, later), Some(2));
        assert_eq!(tray.until_change(later), None);
    }

    #[test]
    fn critical_messages_go_first() {
        let now = Instant::now();
        let mut tray = Tray::new();
        tray.add(message(1, Urgency::Normal), now);
        tray.add(message(2, Urgency::Critical), now);
        tray.update(now, FREE);
        assert_eq!(shown(&tray, now), Some(2));
    }

    #[test]
    fn the_pointer_keeps_a_message_open() {
        let now = Instant::now();
        let mut tray = Tray::new();
        tray.add(message(1, Urgency::Normal), now);
        tray.update(now, FREE);
        let hovered = Surroundings {
            hovered: Some(1),
            ..FREE
        };
        let later = now + BANNER_TIME;
        tray.update(later, hovered);
        assert_eq!(tray.until_change(later), Some(BANNER_TIME));
    }

    #[test]
    fn short_lived_messages_expire_when_nobody_can_see_them() {
        let now = Instant::now();
        let mut tray = Tray::new();
        let transient = Notification {
            is_transient: true,
            ..message(1, Urgency::Normal)
        };
        tray.add(transient, now);
        tray.add(message(2, Urgency::Normal), now);
        let covered = Surroundings {
            is_covered: true,
            ..FREE
        };
        assert_eq!(tray.update(now, covered), [1]);
        assert_eq!(tray.notifications().len(), 1);
        assert_eq!(shown(&tray, now), None);
    }

    #[test]
    fn old_messages_make_room() {
        let now = Instant::now();
        let mut tray = Tray::new();
        for id in 0..MAX_KEPT as u32 {
            assert!(tray.add(message(id, Urgency::Normal), now).is_empty());
        }
        assert_eq!(tray.add(message(1000, Urgency::Normal), now), [0]);
        tray.add(message(1000, Urgency::Normal), now);
        assert_eq!(tray.notifications().len(), MAX_KEPT);
    }
}
