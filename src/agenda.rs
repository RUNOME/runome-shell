//! What the menu of the clock knows about the days, the time elsewhere and the weather.

use std::{env, io};

use jiff::{
    Timestamp, ToSpan, ZonedDateTime,
    civil::{Date, Time},
    tz::TimeZone,
};
use rmutter::Waker;
use runome_settings_daemon::{
    Settings,
    client::{
        ServiceLink,
        agenda::{Agenda as AgendaService, AgendaRequest},
        weather::Weather,
    },
    events::CalendarEvent,
    forecast::{Forecast, WeatherHour},
    places::Place,
};

use crate::{
    calendar_cards::{CardsContent, ClockRow, EventRow, HourColumn, WeatherCard, WeatherRow},
    menus::{DAYS_SHOWN, first_shown_day},
};

/// How many of the next hours the weather shows.
const HOURS_SHOWN: usize = 5;
const SECONDS_PER_HOUR: i64 = 3600;

/// The links to the calendars and the weather, and the day that the user looks at.
pub struct Agenda {
    events: ServiceLink<AgendaService>,
    weather: ServiceLink<Weather>,
    /// The month whose events were asked for last.
    asked_month: Option<Date>,
    pub selected: Date,
}

/// Returns the first and the last day of an event.
fn days_of(event: &CalendarEvent, zone: &TimeZone) -> Option<(Date, Date)> {
    let zone = if event.is_all_day { &TimeZone::UTC } else { zone };
    let day = |seconds| {
        Some(
            Timestamp::from_second(seconds)
                .ok()?
                .to_zoned_datetime(zone.clone())
                .date(),
        )
    };
    // An event that ends at midnight does not touch the next day.
    let last_second = (event.end - 1).max(event.start);
    Some((day(event.start)?, day(last_second)?))
}

fn time_text(time: Time, is_24h: bool) -> String {
    let format = if is_24h { "%H:%M" } else { "%-I:%M %p" };
    time.strftime(format).to_string()
}

fn event_row(event: &CalendarEvent, day: Date, zone: &TimeZone, is_24h: bool) -> EventRow {
    let time = || {
        let start = Timestamp::from_second(event.start)
            .ok()?
            .to_zoned_datetime(zone.clone());
        // An event that began earlier has no time on this day.
        (start.date() == day && !event.is_all_day).then(|| time_text(start.time(), is_24h))
    };
    let title = if event.location.is_empty() {
        event.title.clone()
    } else {
        format!("{} ({})", event.title, event.location)
    };
    EventRow {
        time: time().unwrap_or_else(|| "All Day".to_owned()),
        title,
        id: event.id.clone(),
    }
}

/// Returns how many hours another place is ahead, such as `+5:30`.
fn offset_text(now: &ZonedDateTime, there: &ZonedDateTime) -> String {
    const MINUTES_PER_HOUR: i32 = 60;
    const SECONDS_PER_MINUTE: i32 = 60;
    let minutes = (there.offset().seconds() - now.offset().seconds()) / SECONDS_PER_MINUTE;
    let sign = if minutes < 0 { '−' } else { '+' };
    let (hours, rest) = (minutes.abs() / MINUTES_PER_HOUR, minutes.abs() % MINUTES_PER_HOUR);
    match (hours, rest) {
        (0, 0) => "±0".to_owned(),
        (_, 0) => format!("{sign}{hours}"),
        _ => format!("{sign}{hours}:{rest:02}"),
    }
}

fn clock_row(place: &Place, now: &ZonedDateTime, is_24h: bool) -> Option<ClockRow> {
    let there = now.in_tz(&place.zone).ok()?;
    Some(ClockRow {
        name: place.name.clone(),
        time: time_text(there.time(), is_24h),
        offset: offset_text(now, &there),
    })
}

/// Returns the hours from now on.
fn next_hours<'a>(forecast: &'a Forecast, now: &ZonedDateTime) -> impl Iterator<Item = &'a WeatherHour> + use<'a> {
    let now = now.timestamp().as_second();
    forecast
        .hours
        .iter()
        .filter(move |hour| hour.time + SECONDS_PER_HOUR > now)
}

/// Decides how temperatures are written from the locale that the session has for measures.
fn is_fahrenheit(settings: &Settings) -> bool {
    let locale = ["LC_ALL", "LC_MEASUREMENT", "LANG"]
        .into_iter()
        .filter_map(|name| env::var(name).ok())
        .find(|locale| !locale.is_empty());
    settings.temperature_scale.is_fahrenheit(&locale.unwrap_or_default())
}

fn weather_card(settings: &Settings, forecasts: &[Forecast], now: &ZonedDateTime) -> WeatherCard {
    let is_fahrenheit = is_fahrenheit(settings);
    let forecast_of = |place: &Place| {
        let key = (place.latitude_hundredths, place.longitude_hundredths);
        forecasts.iter().find(|forecast| forecast.place == key)
    };
    let column = |place: &Place, hour: &WeatherHour| {
        let time = Timestamp::from_second(hour.time).ok()?.in_tz(&place.zone).ok()?;
        let format = if settings.is_clock_24h { "%H:%M" } else { "%-I %p" };
        Some(HourColumn {
            time: time.strftime(format).to_string(),
            symbol: hour.sky().symbol,
            degrees: format!("{}°", hour.degrees(is_fahrenheit)),
        })
    };
    let hours = settings.weather_places.first().and_then(|place| {
        let hours = next_hours(forecast_of(place)?, now).take(HOURS_SHOWN);
        Some(hours.filter_map(|hour| column(place, hour)).collect())
    });
    let row = |place: &Place| {
        let hour = forecast_of(place).and_then(|forecast| next_hours(forecast, now).next());
        WeatherRow {
            name: place.name.clone(),
            symbol: hour.map_or("", |hour| hour.sky().symbol),
            words: hour.map_or("", |hour| hour.sky().words),
            degrees: hour.map_or_else(|| "–".to_owned(), |hour| format!("{}°", hour.degrees(is_fahrenheit))),
        }
    };
    WeatherCard {
        places: settings.weather_places.iter().map(row).collect(),
        hours: hours.unwrap_or_default(),
    }
}

impl Agenda {
    pub fn start(waker: &Waker) -> io::Result<Self> {
        let wake = || {
            let waker = waker.clone();
            move || waker.wake()
        };
        Ok(Self {
            events: ServiceLink::start(wake())?,
            weather: ServiceLink::start(wake())?,
            asked_month: None,
            selected: ZonedDateTime::now().date(),
        })
    }

    /// Takes in what changed, and returns why an event could not be changed.
    pub fn refresh(&mut self) -> Option<String> {
        self.events.refresh();
        self.weather.refresh();
        self.events.take_problem()
    }

    /// Asks for the events of the days that a month shows, also when it was asked for before.
    pub fn read_month(&mut self, month: Date) {
        let first = first_shown_day(month);
        let zone = TimeZone::system();
        let seconds = |day: Date| Some(day.to_zoned_datetime(zone.clone()).ok()?.timestamp().as_second());
        // One more day on both sides covers whole days, which count in universal time.
        let from = seconds(first.saturating_sub(1.day()));
        let until = seconds(first.saturating_add((DAYS_SHOWN + 1).days()));
        if let (Some(from), Some(until)) = (from, until) {
            self.events.request(AgendaRequest::Show { from, until });
        }
        self.asked_month = Some(month.first_of_month());
    }

    /// Asks for the events of a month that came into view.
    pub fn follow_month(&mut self, month: Date) {
        if self.asked_month != Some(month.first_of_month()) {
            self.read_month(month);
        }
    }

    pub fn add(&mut self, event: CalendarEvent) {
        self.events.request(AgendaRequest::Add(event));
    }

    pub fn remove(&mut self, id: String) {
        self.events.request(AgendaRequest::Remove(id));
    }

    /// Returns the name of an event of the selected day that can be removed, counted from the top.
    pub fn event_id(&self, place: usize) -> Option<String> {
        let zone = TimeZone::system();
        let event = self.events_on(self.selected, &zone).nth(place)?;
        Some(event.id.clone()).filter(|id| !id.is_empty())
    }

    fn events_on<'a>(&'a self, day: Date, zone: &'a TimeZone) -> impl Iterator<Item = &'a CalendarEvent> {
        let happens = move |event: &&CalendarEvent| {
            days_of(event, zone).is_some_and(|(first, last)| (first..=last).contains(&day))
        };
        // Events of whole days stand above those with a time.
        let (whole, timed): (Vec<_>, Vec<_>) = self
            .events
            .state()
            .iter()
            .filter(happens)
            .partition(|event| event.is_all_day);
        whole.into_iter().chain(timed)
    }

    /// Returns for every day that a month shows whether something happens.
    pub fn busy_days(&self, month: Date) -> Vec<bool> {
        let (first, zone) = (first_shown_day(month), TimeZone::system());
        let day = |offset: i64| {
            self.events_on(first.saturating_add(offset.days()), &zone)
                .next()
                .is_some()
        };
        (0..DAYS_SHOWN).map(day).collect()
    }

    /// Returns what the cards below the days show.
    pub fn cards(&self, settings: &Settings, now: &ZonedDateTime) -> CardsContent {
        let zone = TimeZone::system();
        let today = now.date();
        let title = match self.selected {
            day if day == today => "Today".to_owned(),
            day if today.tomorrow().is_ok_and(|tomorrow| day == tomorrow) => "Tomorrow".to_owned(),
            day => day.strftime("%A, %B %-d").to_string(),
        };
        let row = |event| event_row(event, self.selected, &zone, settings.is_clock_24h);
        let clock = |place| clock_row(place, now, settings.is_clock_24h);
        CardsContent {
            title,
            events: self.events_on(self.selected, &zone).map(row).collect(),
            clocks: settings.clock_places.iter().filter_map(clock).collect(),
            weather: weather_card(settings, self.weather.state(), now),
        }
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    fn zone(name: &str) -> TimeZone {
        TimeZone::get(name).expect("the zone is known")
    }

    fn at(text: &str) -> i64 {
        text.parse::<Timestamp>().expect("the time is valid").as_second()
    }

    fn event(start: &str, end: &str, is_all_day: bool) -> CalendarEvent {
        CalendarEvent {
            start: at(start),
            end: at(end),
            is_all_day,
            title: "Dentist".to_owned(),
            ..CalendarEvent::default()
        }
    }

    #[test]
    fn events_are_on_the_days_of_the_user() {
        let new_york = zone("America/New_York");
        let evening = event("2027-01-06T03:00:00Z", "2027-01-06T05:00:00Z", false);
        assert_eq!(days_of(&evening, &new_york), Some((date(2027, 1, 5), date(2027, 1, 5))));
        let trip = event("2027-01-05T00:00:00Z", "2027-01-07T00:00:00Z", true);
        assert_eq!(days_of(&trip, &new_york), Some((date(2027, 1, 5), date(2027, 1, 6))));
    }

    #[test]
    fn events_say_when_they_begin_on_their_first_day() {
        let new_york = zone("America/New_York");
        let night = event("2027-01-06T03:30:00Z", "2027-01-06T09:00:00Z", false);
        let time = |day, is_24h| event_row(&night, day, &new_york, is_24h).time;
        assert_eq!(time(date(2027, 1, 5), true), "22:30");
        assert_eq!(time(date(2027, 1, 5), false), "10:30 PM");
        assert_eq!(time(date(2027, 1, 6), true), "All Day");
    }

    #[test]
    fn clocks_tell_how_far_ahead_they_are() {
        let now = date(2027, 1, 5)
            .at(12, 0, 0, 0)
            .to_zoned_datetime(zone("America/New_York"))
            .expect("the time is valid");
        let offset = |name: &str| offset_text(&now, &now.in_tz(name).expect("the zone is known"));
        assert_eq!(offset("Asia/Tokyo"), "+14");
        assert_eq!(offset("America/Los_Angeles"), "−3");
        assert_eq!(offset("Asia/Kolkata"), "+10:30");
        assert_eq!(offset("America/Toronto"), "±0");
    }

    #[test]
    fn the_weather_begins_now() {
        let now = date(2027, 1, 5)
            .at(12, 30, 0, 0)
            .to_zoned_datetime(zone("Europe/Oslo"))
            .expect("the time is valid");
        let hour = |offset: i64| WeatherHour {
            time: at("2027-01-05T09:00:00Z") + offset * SECONDS_PER_HOUR,
            temperature_tenths: i32::try_from(offset * 10).expect("the number is small"),
            sky: "rain".to_owned(),
        };
        let forecast = Forecast {
            place: (5991, 1075),
            hours: (0..12).map(hour).collect(),
        };
        let settings = Settings {
            is_clock_24h: true,
            weather_places: vec![Place {
                name: "Oslo".to_owned(),
                zone: "Europe/Oslo".to_owned(),
                latitude_hundredths: 5991,
                longitude_hundredths: 1075,
                ..Place::default()
            }],
            temperature_scale: runome_settings_daemon::settings::TemperatureScale::Celsius,
            ..Settings::default()
        };
        let card = weather_card(&settings, &[forecast], &now);
        assert_eq!((card.places[0].degrees.as_str(), card.places[0].words), ("2°", "Rain"));
        let times: Vec<&str> = card.hours.iter().map(|hour| hour.time.as_str()).collect();
        assert_eq!(times, ["12:00", "13:00", "14:00", "15:00", "16:00"]);
        let unknown = weather_card(&settings, &[], &now);
        assert!(unknown.hours.is_empty());
        assert_eq!(unknown.places[0].degrees, "–");
    }
}
