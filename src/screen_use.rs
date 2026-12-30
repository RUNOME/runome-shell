//! The ways to use a second screen, such as a projector.

use rmutter::is_built_in;
use runome_settings_daemon::{Settings, screens::change_screen};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenUse {
    Mirror,
    Join,
    External,
    BuiltIn,
}

impl ScreenUse {
    /// Lists what makes sense with the screens that have a cable.
    pub fn choices(connected: &[String]) -> &'static [Self] {
        let has_built_in = connected.iter().any(|name| is_built_in(name));
        match connected.len() {
            0 | 1 => &[],
            _ if has_built_in => &[Self::Mirror, Self::Join, Self::External, Self::BuiltIn],
            _ => &[Self::Mirror, Self::Join],
        }
    }

    /// Returns how the screens are used now.
    pub fn current(connected: &[String], settings: &Settings) -> Self {
        let is_off = |name: &String| {
            settings
                .screens
                .iter()
                .any(|screen| screen.name == *name && screen.is_off)
        };
        let is_built_in = |name: &&String| is_built_in(name);
        let (built_in, others): (Vec<_>, Vec<_>) = connected.iter().partition(is_built_in);
        if !built_in.is_empty() && built_in.into_iter().all(is_off) {
            Self::External
        } else if !others.is_empty() && others.into_iter().all(is_off) {
            Self::BuiltIn
        } else if settings.is_mirroring {
            Self::Mirror
        } else {
            Self::Join
        }
    }

    /// Changes the settings so that the screens are used this way.
    pub fn apply(self, connected: &[String], settings: &mut Settings) {
        settings.is_mirroring = self == Self::Mirror;
        for name in connected {
            let is_off = match self {
                Self::Mirror | Self::Join => false,
                Self::External => is_built_in(name),
                Self::BuiltIn => !is_built_in(name),
            };
            change_screen(&mut settings.screens, name, |screen| screen.is_off = is_off);
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Mirror => "Mirror",
            Self::Join => "Join Displays",
            Self::External => "External Only",
            Self::BuiltIn => "Built-in Only",
        }
    }

    pub fn symbol(self) -> &'static str {
        match self {
            Self::Mirror => "view-mirror-symbolic",
            Self::Join => "video-joined-displays-symbolic",
            Self::External => "video-single-display-symbolic",
            Self::BuiltIn => "video-display-symbolic",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_way_is_the_one_in_use_after_it_was_chosen() {
        let connected = ["eDP-1", "HDMI-A-1"].map(str::to_owned);
        let mut settings = Settings::default();
        assert_eq!(ScreenUse::current(&connected, &settings), ScreenUse::Join);
        for way in ScreenUse::choices(&connected) {
            way.apply(&connected, &mut settings);
            assert_eq!(ScreenUse::current(&connected, &settings), *way);
        }
    }

    #[test]
    fn one_screen_leaves_no_choice() {
        assert!(ScreenUse::choices(&["eDP-1".to_owned()]).is_empty());
        let desktop = ["DP-1", "DP-2"].map(str::to_owned);
        assert_eq!(ScreenUse::choices(&desktop), [ScreenUse::Mirror, ScreenUse::Join]);
    }
}
