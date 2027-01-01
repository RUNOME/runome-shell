//! Reads what the user types to put something in the calendar, such as `14:00-15:30 Dentist`.

use jiff::{
    ToSpan, ZonedDateTime,
    civil::{Date, Time},
    tz::TimeZone,
};
use runome_settings_daemon::events::CalendarEvent;

const USUAL_LENGTH_HOURS: i64 = 1;
const HOURS_BEFORE_NOON: i8 = 12;

/// Splits the sign for before or after noon from a time.
fn split_half(text: &str) -> (&str, Option<bool>) {
    for (ending, is_after_noon) in [("am", false), ("pm", true)] {
        if let Some(time) = text.strip_suffix(ending) {
            return (time.trim_end(), Some(is_after_noon));
        }
    }
    (text, None)
}

/// Reads a time such as `14:00`, `2:30pm` or `2 pm`, where a lone number is no time.
fn read_time(text: &str) -> Option<Time> {
    let text = text.to_lowercase();
    let (numbers, half) = split_half(&text);
    let (hour, minute) = match numbers.split_once(':') {
        Some((hour, minute)) if minute.len() == 2 => (hour.parse().ok()?, minute.parse().ok()?),
        Some(_) => return None,
        None => (half.and(numbers.parse().ok())?, 0),
    };
    let hour: i8 = match half {
        None => hour,
        Some(_) if !(1..=HOURS_BEFORE_NOON).contains(&hour) => return None,
        Some(is_after_noon) => hour % HOURS_BEFORE_NOON + if is_after_noon { HOURS_BEFORE_NOON } else { 0 },
    };
    Time::new(hour, minute, 0, 0).ok()
}

/// Reads one time, or two with a line between them.
fn read_times(text: &str) -> Option<(Time, Option<Time>)> {
    let Some((start, end)) = text.split_once(['-', '–']) else {
        return Some((read_time(text)?, None));
    };
    let end_time = read_time(end.trim())?;
    // The sign for the half of the day often stands only at the end, as in 2-3pm.
    let (_, half) = split_half(end);
    let suffix = match half {
        Some(true) => "pm",
        Some(false) => "am",
        None => "",
    };
    let start = start.trim();
    let start_time = read_time(start).filter(|_| half.is_none() || split_half(&start.to_lowercase()).1.is_some());
    Some((
        start_time.or_else(|| read_time(&format!("{start}{suffix}")))?,
        Some(end_time),
    ))
}

/// Separates the times at the start from the title, where `2 pm` is two words.
fn split_times(text: &str) -> Option<((Time, Option<Time>), &str)> {
    let ends: Vec<usize> = text.match_indices(' ').map(|(place, _)| place).collect();
    const MAX_WORDS: usize = 5;
    // The longest beginning that is a time counts, so that nothing of it ends up in the title.
    ends.iter().take(MAX_WORDS).rev().find_map(|end| {
        let times = read_times(&text[..*end])?;
        Some((times, text[*end..].trim()))
    })
}

fn seconds(day: Date, time: Time, zone: &TimeZone) -> Option<i64> {
    let moment: ZonedDateTime = day.to_datetime(time).to_zoned_datetime(zone.clone()).ok()?;
    Some(moment.timestamp().as_second())
}

/// Returns the event that a text means on a day, or nothing without a title.
pub fn read_event(text: &str, day: Date, zone: &TimeZone) -> Option<CalendarEvent> {
    let text = text.trim();
    let Some(((start, end), title)) = split_times(text) else {
        let midnight = |day: Date| seconds(day, Time::midnight(), &TimeZone::UTC);
        return Some(CalendarEvent {
            start: midnight(day)?,
            end: midnight(day.tomorrow().ok()?)?,
            is_all_day: true,
            title: Some(text)
                .filter(|title| !title.is_empty() && read_times(title).is_none())?
                .to_owned(),
            ..CalendarEvent::default()
        });
    };
    let start_seconds = seconds(day, start, zone)?;
    let end_seconds = match end {
        // An end before the start is on the next day.
        Some(end) if end <= start => seconds(day.tomorrow().ok()?, end, zone)?,
        Some(end) => seconds(day, end, zone)?,
        None => start_seconds + USUAL_LENGTH_HOURS.hours().total(jiff::Unit::Second).ok()? as i64,
    };
    Some(CalendarEvent {
        start: start_seconds,
        end: end_seconds,
        title: Some(title).filter(|title| !title.is_empty())?.to_owned(),
        ..CalendarEvent::default()
    })
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    fn read(text: &str) -> Option<(String, String)> {
        let zone = TimeZone::get("America/New_York").expect("the zone is known");
        let event = read_event(text, date(2027, 1, 5), &zone)?;
        if event.is_all_day {
            return Some(("all day".to_owned(), event.title));
        }
        let time = |seconds: i64| {
            let time = jiff::Timestamp::from_second(seconds).expect("the time is valid");
            time.to_zoned_datetime(zone.clone()).strftime("%d %H:%M").to_string()
        };
        Some((format!("{} to {}", time(event.start), time(event.end)), event.title))
    }

    fn reads(text: &str, times: &str, title: &str) {
        assert_eq!(read(text), Some((times.to_owned(), title.to_owned())), "{text}");
    }

    #[test]
    fn times_are_read_the_way_people_write_them() {
        reads("14:00 Dentist", "05 14:00 to 05 15:00", "Dentist");
        reads("2pm Dentist", "05 14:00 to 05 15:00", "Dentist");
        reads(
            "2:30 PM Dentist at Main Street",
            "05 14:30 to 05 15:30",
            "Dentist at Main Street",
        );
        reads("12am Party", "05 00:00 to 05 01:00", "Party");
        reads("12 pm Lunch", "05 12:00 to 05 13:00", "Lunch");
    }

    #[test]
    fn two_times_are_the_start_and_the_end() {
        reads("9:00-10:30 Meeting", "05 09:00 to 05 10:30", "Meeting");
        reads("2-3pm Call", "05 14:00 to 05 15:00", "Call");
        reads("11am - 1pm Brunch", "05 11:00 to 05 13:00", "Brunch");
        reads("22:00-2:00 Night shift", "05 22:00 to 06 02:00", "Night shift");
    }

    #[test]
    fn everything_else_is_a_whole_day() {
        reads("Birthday of Amy", "all day", "Birthday of Amy");
        reads("3 friends visit", "all day", "3 friends visit");
        reads("25:00 is no time", "all day", "25:00 is no time");
    }

    #[test]
    fn an_event_needs_a_title() {
        assert_eq!(read(""), None);
        assert_eq!(read("  "), None);
        assert_eq!(read("14:00"), None);
    }
}
