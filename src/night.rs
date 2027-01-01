//! Decides when the screens have warm colors.

use runome_settings_daemon::settings::Settings;

/// Follows the switch for warm colors, which works at once when somebody uses it during the day.
#[derive(Default)]
pub struct Night {
    /// The last position of the switch, or nothing before the settings were read.
    was_on: Option<bool>,
    /// Whether the colors are warm before the evening because somebody asked for them.
    is_early: bool,
}

impl Night {
    /// Returns the color of the screens, or nothing for the usual one.
    pub fn warmth(&mut self, settings: &Settings, hour: u8) -> Option<u32> {
        let planned = settings.warmth_at(hour);
        let is_on = settings.has_night_light;
        let was_switched_on = is_on && self.was_on == Some(false);
        self.was_on = Some(is_on);
        // From the evening on, the plan decides when the colors change back.
        self.is_early = is_on && planned.is_none() && (self.is_early || was_switched_on);
        planned.or_else(|| self.is_early.then_some(settings.night_light_kelvin))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AFTERNOON: u8 = 18;
    const EVENING: u8 = 21;
    const MORNING: u8 = 9;

    fn settings(has_night_light: bool) -> Settings {
        Settings {
            has_night_light,
            ..Settings::default()
        }
    }

    #[test]
    fn a_switch_during_the_day_works_until_the_next_morning() {
        let (on, off) = (settings(true), settings(false));
        let mut night = Night::default();
        assert_eq!(night.warmth(&off, AFTERNOON), None);
        for hour in [AFTERNOON, AFTERNOON + 1, EVENING] {
            assert_eq!(night.warmth(&on, hour), Some(on.night_light_kelvin));
        }
        assert_eq!(night.warmth(&on, MORNING), None);
        assert_eq!(night.warmth(&on, AFTERNOON), None, "the next day follows the plan");
        assert_eq!(night.warmth(&off, EVENING), None);
    }

    #[test]
    fn a_login_during_the_day_follows_the_plan() {
        let mut night = Night::default();
        assert_eq!(night.warmth(&settings(true), AFTERNOON), None);
        assert!(night.warmth(&settings(true), EVENING).is_some());
    }
}
