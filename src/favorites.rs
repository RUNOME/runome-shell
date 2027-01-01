//! The applications in the dock before the user pins any.

use std::{fs, process::Command, time::Duration};

use rtk::{apps::AppSystem, file_apps, programs::output_within};
use tracing::{debug, info};

/// Where GNOME keeps the applications the user pinned there.
const GNOME_FAVORITES: &str = "/org/gnome/shell/favorite-apps";
/// Where Plasma keeps what its panels show.
const PLASMA_PANELS: &str = "plasma-org.kde.plasma.desktop-appletsrc";
/// With fewer favorites from another desktop, the usual applications join them.
const MIN_FAVORITES: usize = 6;

/// Our own applications for the ones of GNOME.
const REPLACED: [(&str, &str); 4] = [
    ("org.gnome.Nautilus", "org.runome.Nautilus"),
    ("org.gnome.TextEditor", "org.runome.TextEditor"),
    ("org.gnome.Console", "org.runome.Console"),
    ("org.gnome.Settings", "org.runome.Settings"),
];

/// What Ubuntu pins, and the tools that belong to a desktop, where the first installed one of each group counts.
const USUAL: [&[&str]; 9] = [
    &[
        "firefox",
        "firefox_firefox",
        "org.mozilla.firefox",
        "google-chrome",
        "chromium",
        "brave-browser",
        "org.gnome.Epiphany",
    ],
    &[
        "thunderbird",
        "thunderbird_thunderbird",
        "org.mozilla.Thunderbird",
        "org.gnome.Evolution",
    ],
    &["org.runome.Nautilus", "org.gnome.Nautilus"],
    &["org.gnome.Rhythmbox3", "rhythmbox", "org.gnome.Music"],
    &["libreoffice-writer", "org.libreoffice.LibreOffice.writer"],
    &["snap-store_snap-store", "org.gnome.Software", "org.kde.discover"],
    &["org.runome.TextEditor", "org.gnome.TextEditor"],
    &["org.runome.Console", "org.gnome.Console"],
    &["org.runome.Settings", "org.gnome.Settings"],
];

/// Reads names between quotes, which is how GNOME writes a list.
fn quoted_names(text: &str) -> Vec<String> {
    let parts = text.split('\'').skip(1).step_by(2);
    parts.map(|name| name.trim_end_matches(".desktop").to_owned()).collect()
}

/// Reads the applications in the task lists of Plasma.
fn plasma_names(text: &str) -> Vec<String> {
    let lists = text.lines().filter_map(|line| line.strip_prefix("launchers="));
    let entries = lists.flat_map(|list| list.split(','));
    let names = entries.filter_map(|entry| entry.trim().strip_prefix("applications:"));
    names.map(|name| name.trim_end_matches(".desktop").to_owned()).collect()
}

fn from_gnome() -> Vec<String> {
    // The desktop waits for this while it starts.
    const LIMIT: Duration = Duration::from_secs(2);
    match output_within(Command::new("dconf").args(["read", GNOME_FAVORITES]), "", LIMIT) {
        Ok(output) => quoted_names(&String::from_utf8_lossy(&output.stdout)),
        Err(error) => {
            debug!(%error, "There are no favorites of GNOME");
            Vec::new()
        }
    }
}

fn from_plasma() -> Vec<String> {
    let file = file_apps::config_home().map(|folder| folder.join(PLASMA_PANELS));
    let text = file.and_then(|file| fs::read_to_string(file).ok());
    text.map(|text| plasma_names(&text)).unwrap_or_default()
}

/// Chooses installed applications, starting with the ones the user liked in another desktop.
fn choose(liked: &[String], apps: &AppSystem) -> Vec<String> {
    let is_installed = |id: &str| apps.position(id).is_some();
    let mut chosen: Vec<String> = Vec::new();
    for id in liked {
        let ours = REPLACED
            .iter()
            .find(|(theirs, ours)| theirs == id && is_installed(ours));
        let id = ours.map_or(id.as_str(), |(_, ours)| ours);
        if is_installed(id) && !chosen.iter().any(|known| known == id) {
            chosen.push(id.to_owned());
        }
    }
    if chosen.len() >= MIN_FAVORITES {
        return chosen;
    }
    for group in USUAL {
        let has_one = chosen.iter().any(|known| group.contains(&known.as_str()));
        if let Some(id) = group.iter().find(|id| is_installed(id)).filter(|_| !has_one) {
            chosen.push((*id).to_owned());
        }
    }
    chosen
}

/// Returns the applications for the dock of a user who never changed it.
pub fn find(apps: &AppSystem) -> Vec<String> {
    let mut liked = from_gnome();
    if liked.is_empty() {
        liked = from_plasma();
    }
    let chosen = choose(&liked, apps);
    info!(?liked, ?chosen, "Filled the dock");
    chosen
}

#[cfg(test)]
mod tests {
    use rtk::apps::App;

    use super::*;

    fn installed(ids: &[&str]) -> AppSystem {
        AppSystem::from_apps(ids.iter().map(|id| App::named(*id, *id)).collect())
    }

    #[test]
    fn favorites_of_other_desktops_are_understood() {
        let gnome = "['org.gnome.Calendar.desktop', 'firefox.desktop']\n";
        assert_eq!(quoted_names(gnome), ["org.gnome.Calendar", "firefox"]);
        assert!(quoted_names("").is_empty());
        let plasma =
            "[Applet]\nlaunchers=applications:org.kde.dolphin.desktop,preferred://browser,applications:vlc.desktop\n";
        assert_eq!(plasma_names(plasma), ["org.kde.dolphin", "vlc"]);
    }

    #[test]
    fn enough_favorites_stay_as_they_are() {
        let apps = installed(&[
            "a",
            "b",
            "c",
            "d",
            "e",
            "org.gnome.Nautilus",
            "org.runome.Nautilus",
            "firefox",
        ]);
        let liked = ["c", "org.gnome.Nautilus", "gone", "a", "b", "d", "e"].map(str::to_owned);
        assert_eq!(choose(&liked, &apps), ["c", "org.runome.Nautilus", "a", "b", "d", "e"]);
    }

    #[test]
    fn the_usual_applications_help_out_when_they_are_installed() {
        let apps = installed(&[
            "chromium",
            "org.runome.Nautilus",
            "libreoffice-writer",
            "org.runome.Console",
        ]);
        let usual = [
            "chromium",
            "org.runome.Nautilus",
            "libreoffice-writer",
            "org.runome.Console",
        ];
        assert_eq!(choose(&[], &apps), usual);
        let liked = ["org.runome.Console".to_owned()];
        assert_eq!(choose(&liked, &apps)[..2], ["org.runome.Console", "chromium"]);
    }
}
