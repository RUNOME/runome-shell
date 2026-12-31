//! Counts the time at the screen and reminds the user to take breaks.

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use jiff::{Timestamp, ZonedDateTime, civil::Date};
use runome_settings_daemon::settings::length_text;
use runome_settings_daemon::{
    Settings,
    client::screen_time::{ScreenTime, day_of, screen_time_file},
};
use tracing::warn;

use crate::notifications::{Action, EYE_BREAK_ID, MOVE_BREAK_ID, Notification, SCREEN_LIMIT_ID, Urgency};

const SKIP: &str = "skip-break";
const DELAY: &str = "delay-break";
/// How long a break waits after the user asked for more time.
const DELAY_TIME: Duration = Duration::from_mins(3);
const EYE_WORK: Duration = Duration::from_mins(20);
const EYE_BREAK: Duration = Duration::from_secs(20);
/// Without input for longer, nobody seems to look at the screen.
const LONGEST_PAUSE: Duration = Duration::from_mins(2);
/// Longer gaps between two looks mean that the computer slept.
const LONGEST_STEP: Duration = Duration::from_mins(2);
const SAVE_INTERVAL: Duration = Duration::from_mins(1);

/// How long the user works before a break and how long the break is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Schedule {
    work: Duration,
    pause: Duration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Turn {
    /// It is time for a break.
    Begins,
    /// The user has rested for long enough.
    Ends,
}

/// Knows when the next break is due.
#[derive(Debug, Default)]
struct Reminder {
    worked: Duration,
    is_due: bool,
}

impl Reminder {
    /// Adds some work, where every pause that is long enough counts as a break.
    fn follow(&mut self, schedule: Schedule, worked: Duration, idle: Duration) -> Option<Turn> {
        if idle >= schedule.pause {
            let was_due = self.is_due;
            *self = Self::default();
            return was_due.then_some(Turn::Ends);
        }
        self.worked += worked;
        if self.is_due || self.worked < schedule.work {
            return None;
        }
        self.is_due = true;
        Some(Turn::Begins)
    }

    /// Lets the user work on for a while.
    fn delay(&mut self, schedule: Schedule) {
        self.worked = schedule.work.saturating_sub(DELAY_TIME);
        self.is_due = false;
    }

    /// Returns when something changes while the user goes on like now.
    fn until_change(&self, schedule: Schedule, idle: Duration) -> Duration {
        if self.is_due {
            schedule.pause.saturating_sub(idle)
        } else {
            schedule.work.saturating_sub(self.worked)
        }
    }
}

/// What the desktop does about the time at the screen.
#[derive(Debug, Default)]
pub struct News {
    pub shown: Vec<Notification>,
    /// Messages that have become pointless.
    pub outdated: Vec<u32>,
    /// Whether a break is over, which the user may not see.
    pub is_break_over: bool,
}

/// The state of the desktop that matters here.
#[derive(Clone, Copy, Debug)]
pub struct UserState {
    pub now: Instant,
    /// How long there was no input.
    pub idle: Duration,
    pub is_locked: bool,
}

pub struct Wellbeing {
    /// Where the time is kept, or nothing without a home folder.
    file: Option<PathBuf>,
    time: ScreenTime,
    /// The part of a second that is not counted yet.
    rest: Duration,
    unsaved: Duration,
    seen: Option<Instant>,
    eyes: Reminder,
    moves: Reminder,
    /// The day whose limit the user knows about.
    limit_told: Option<Date>,
}

fn eye_schedule(settings: &Settings) -> Option<Schedule> {
    settings.has_eye_breaks.then_some(Schedule {
        work: EYE_WORK,
        pause: EYE_BREAK,
    })
}

fn move_schedule(settings: &Settings) -> Option<Schedule> {
    let (work, pause) = settings.move_schedule.minutes();
    settings.has_move_breaks.then_some(Schedule {
        work: Duration::from_mins(u64::from(work)),
        pause: Duration::from_mins(u64::from(pause)),
    })
}

fn message(id: u32, title: &str, body: String, actions: &[(&str, &str)]) -> Notification {
    let action = |(key, label): &(&str, &str)| Action {
        key: (*key).to_owned(),
        label: (*label).to_owned(),
    };
    Notification {
        id,
        app_name: "Wellbeing".to_owned(),
        app_id: None,
        icon: "emote-love-symbolic".to_owned(),
        image: None,
        title: title.to_owned(),
        body,
        actions: actions.iter().map(action).collect(),
        urgency: Urgency::Normal,
        is_transient: false,
        is_resident: false,
        arrived: Timestamp::now(),
    }
}

fn break_message(id: u32) -> Notification {
    const ACTIONS: [(&str, &str); 2] = [(DELAY, "In 3 Minutes"), (SKIP, "Skip")];
    if id == EYE_BREAK_ID {
        let body = format!("Look at something far away for {} seconds.", EYE_BREAK.as_secs());
        message(id, "Rest Your Eyes", body, &ACTIONS)
    } else {
        let body = "Stand up and move around for a while.".to_owned();
        message(id, "Time to Move", body, &ACTIONS)
    }
}

impl Wellbeing {
    pub fn new(data_folder: Option<PathBuf>) -> Self {
        let file = data_folder.map(|folder| screen_time_file(&folder));
        let time = file.as_deref().map(ScreenTime::load).transpose();
        let time = time.unwrap_or_else(|error| {
            warn!(%error, "The time at the screen starts from zero");
            None
        });
        Self {
            file,
            time: time.unwrap_or_default(),
            rest: Duration::ZERO,
            unsaved: Duration::ZERO,
            seen: None,
            eyes: Reminder::default(),
            moves: Reminder::default(),
            limit_told: None,
        }
    }

    /// Counts the time since the last look, and returns what the user has to know.
    pub fn follow(&mut self, settings: &Settings, clock: &ZonedDateTime, user: UserState) -> News {
        let passed = self
            .seen
            .replace(user.now)
            .map_or(Duration::ZERO, |seen| user.now.saturating_duration_since(seen));
        let is_used = !user.is_locked && user.idle < LONGEST_PAUSE && passed <= LONGEST_STEP;
        let used = if is_used { passed } else { Duration::ZERO };
        let mut news = News::default();
        let idle = if user.is_locked { Duration::MAX } else { user.idle };
        for (id, reminder, schedule) in [
            (EYE_BREAK_ID, &mut self.eyes, eye_schedule(settings)),
            (MOVE_BREAK_ID, &mut self.moves, move_schedule(settings)),
        ] {
            let Some(schedule) = schedule else {
                *reminder = Reminder::default();
                continue;
            };
            match reminder.follow(schedule, used, idle) {
                Some(Turn::Begins) => news.shown.push(break_message(id)),
                Some(Turn::Ends) => {
                    news.outdated.push(id);
                    news.is_break_over = true;
                }
                None => {}
            }
        }
        if settings.counts_screen_time {
            self.count(day_of(clock), used);
            news.shown.extend(self.limit_message(settings, day_of(clock)));
        }
        news
    }

    fn count(&mut self, day: Date, used: Duration) {
        self.rest += used;
        let whole = self.rest.as_secs();
        if whole > 0 {
            self.time.add(day, u32::try_from(whole).unwrap_or(u32::MAX));
            self.rest -= Duration::from_secs(whole);
        }
        self.unsaved += used;
        if self.unsaved >= SAVE_INTERVAL {
            self.save();
        }
    }

    /// Writes down what was counted.
    pub fn save(&mut self) {
        self.unsaved = Duration::ZERO;
        if let Some(Err(error)) = self.file.as_deref().map(|file| self.time.save(file)) {
            warn!(%error, "The time at the screen is not kept");
        }
    }

    fn limit_message(&mut self, settings: &Settings, day: Date) -> Option<Notification> {
        if !self.is_over_limit(settings, day) || self.limit_told == Some(day) {
            return None;
        }
        self.limit_told = Some(day);
        let limit = length_text(settings.screen_limit_minutes);
        let body = format!("The screen was used for {limit} today.");
        Some(message(SCREEN_LIMIT_ID, "Screen Time Limit Reached", body, &[]))
    }

    fn is_over_limit(&self, settings: &Settings, day: Date) -> bool {
        const SECONDS_PER_MINUTE: u32 = 60;
        let limit = settings.screen_limit_minutes.saturating_mul(SECONDS_PER_MINUTE);
        settings.counts_screen_time && settings.has_screen_limit && self.time.seconds_on(day) >= limit
    }

    /// Returns whether the screen has no colors now.
    pub fn is_gray(&self, settings: &Settings, clock: &ZonedDateTime) -> bool {
        settings.is_gray_after_limit && self.is_over_limit(settings, day_of(clock))
    }

    /// Does what the user chose in a message about a break.
    pub fn answer(&mut self, settings: &Settings, id: u32, key: &str) {
        let (reminder, schedule) = match id {
            EYE_BREAK_ID => (&mut self.eyes, eye_schedule(settings)),
            MOVE_BREAK_ID => (&mut self.moves, move_schedule(settings)),
            _ => return,
        };
        match (key, schedule) {
            (DELAY, Some(schedule)) => reminder.delay(schedule),
            (SKIP, _) => *reminder = Reminder::default(),
            _ => {}
        }
    }

    /// Returns when a break is due or over while the user goes on like now.
    pub fn until_change(&self, settings: &Settings, idle: Duration) -> Option<Duration> {
        let eyes = eye_schedule(settings).map(|schedule| self.eyes.until_change(schedule, idle));
        let moves = move_schedule(settings).map(|schedule| self.moves.until_change(schedule, idle));
        let next = eyes.into_iter().chain(moves).min();
        next.map(|time| time.max(Duration::from_secs(1)))
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    const STEP: Duration = Duration::from_mins(1);

    /// Goes on for some minutes and returns all news with the minute they came in.
    fn go_on(wellbeing: &mut Wellbeing, settings: &Settings, minutes: u32, idle: Duration) -> Vec<(u32, News)> {
        let start = wellbeing.seen.unwrap_or_else(Instant::now);
        let clock = clock(12);
        wellbeing.seen = Some(start);
        let news = (1..=minutes).map(|minute| {
            let user = UserState {
                now: start + STEP * minute,
                idle,
                is_locked: false,
            };
            (minute, wellbeing.follow(settings, &clock, user))
        });
        news.filter(|(_, news)| !news.shown.is_empty() || !news.outdated.is_empty())
            .collect()
    }

    fn clock(hour: i8) -> ZonedDateTime {
        let time = date(2026, 12, 30).at(hour, 0, 0, 0);
        time.in_tz("UTC").expect("the time exists")
    }

    #[test]
    fn eyes_rest_after_twenty_minutes() {
        let settings = Settings {
            has_eye_breaks: true,
            ..Settings::default()
        };
        let mut wellbeing = Wellbeing::new(None);
        let news = go_on(&mut wellbeing, &settings, 50, Duration::ZERO);
        assert_eq!(news.len(), 1, "an ignored break is told once");
        assert_eq!((news[0].0, news[0].1.shown[0].id), (20, EYE_BREAK_ID));
        let over = go_on(&mut wellbeing, &settings, 1, EYE_BREAK);
        assert!(over[0].1.is_break_over && over[0].1.outdated == [EYE_BREAK_ID]);
        let next = go_on(&mut wellbeing, &settings, 20, Duration::ZERO);
        assert_eq!(next[0].0, 20);
    }

    #[test]
    fn a_delayed_break_comes_three_minutes_later() {
        let settings = Settings {
            has_move_breaks: true,
            ..Settings::default()
        };
        let mut wellbeing = Wellbeing::new(None);
        assert_eq!(go_on(&mut wellbeing, &settings, 30, Duration::ZERO)[0].0, 30);
        wellbeing.answer(&settings, MOVE_BREAK_ID, DELAY);
        assert_eq!(go_on(&mut wellbeing, &settings, 30, Duration::ZERO)[0].0, 3);
        wellbeing.answer(&settings, MOVE_BREAK_ID, SKIP);
        assert_eq!(go_on(&mut wellbeing, &settings, 30, Duration::ZERO)[0].0, 30);
    }

    #[test]
    fn pauses_and_sleep_do_not_count() {
        let settings = Settings::default();
        let mut wellbeing = Wellbeing::new(None);
        go_on(&mut wellbeing, &settings, 10, Duration::ZERO);
        go_on(&mut wellbeing, &settings, 10, LONGEST_PAUSE);
        let asleep = UserState {
            now: wellbeing.seen.expect("time has passed") + LONGEST_STEP * 9,
            idle: Duration::ZERO,
            is_locked: false,
        };
        wellbeing.follow(&settings, &clock(12), asleep);
        let day = date(2026, 12, 30);
        assert_eq!(wellbeing.time.seconds_on(day), 10 * 60);
    }

    #[test]
    fn the_limit_is_told_once_and_takes_the_colors() {
        let settings = Settings {
            has_screen_limit: true,
            screen_limit_minutes: 90,
            is_gray_after_limit: true,
            ..Settings::default()
        };
        let mut wellbeing = Wellbeing::new(None);
        assert!(!wellbeing.is_gray(&settings, &clock(12)));
        let news = go_on(&mut wellbeing, &settings, 200, Duration::ZERO);
        assert_eq!(news.len(), 1);
        assert_eq!(news[0].0, 90);
        assert_eq!(
            news[0].1.shown[0].body,
            "The screen was used for 1 hour 30 minutes today."
        );
        assert!(wellbeing.is_gray(&settings, &clock(12)));
        assert!(
            !wellbeing.is_gray(&settings, &clock(2)),
            "the night belongs to the day before"
        );
    }
}
