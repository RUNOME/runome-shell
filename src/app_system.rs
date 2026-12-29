//! Installed applications, read from desktop entry files.

use std::{collections::HashSet, env, fs, path::Path};

use rtk::icons::data_folders;

/// The desktop entry of the settings window.
pub const SETTINGS_APP: &str = "org.rnome.Settings";

const DESKTOP_NAMES: &[&str] = &["RNOME", "GNOME"];
const FALLBACK_ICON: &str = "application-x-executable";
/// Terminals to run text programs in, with the option that comes before the command.
const TERMINALS: &[(&str, &str)] = &[
    ("kgx", "--"),
    ("foot", "--"),
    ("alacritty", "-e"),
    ("kitty", "--"),
    ("xterm", "-e"),
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct App {
    /// File name of the desktop entry without its extension.
    pub id: String,
    pub name: String,
    pub icon: String,
    pub command: Vec<String>,
    /// Other words to find the application by.
    keywords: String,
    /// The name its windows report when it differs from the file name.
    window_class: Option<String>,
}

/// Splits a command line and drops the placeholders for files.
fn split_command(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let (mut is_quoted, mut has_word) = (false, false);
    let mut characters = line.chars();
    while let Some(character) = characters.next() {
        match character {
            '"' => {
                is_quoted = !is_quoted;
                has_word = true;
            }
            '\\' if is_quoted => word.extend(characters.next()),
            '%' if characters.as_str().starts_with('%') => {
                characters.next();
                word.push('%');
                has_word = true;
            }
            '%' => {
                characters.next();
            }
            ' ' if !is_quoted => {
                if has_word {
                    words.push(std::mem::take(&mut word));
                }
                has_word = false;
            }
            other => {
                word.push(other);
                has_word = true;
            }
        }
    }
    if has_word {
        words.push(word);
    }
    words
}

fn is_in_path(program: &str) -> bool {
    if program.contains('/') {
        return Path::new(program).exists();
    }
    env::var_os("PATH").is_some_and(|path| env::split_paths(&path).any(|folder| folder.join(program).exists()))
}

/// Reads a desktop entry, or returns None when it should not be shown.
fn parse_entry(id: &str, text: &str, languages: &[String]) -> Option<App> {
    let lines = text
        .lines()
        .skip_while(|line| line.trim() != "[Desktop Entry]")
        .skip(1)
        .take_while(|line| !line.starts_with('['));
    let pairs: Vec<(&str, &str)> = lines
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim(), value.trim()))
        .collect();
    let plain = |wanted: &str| pairs.iter().find(|(key, _)| *key == wanted).map(|(_, value)| *value);
    let translated = |wanted: &str| {
        languages
            .iter()
            .find_map(|language| plain(&format!("{wanted}[{language}]")))
            .or_else(|| plain(wanted))
    };
    let is_true = |key: &str| plain(key) == Some("true");
    let names_us =
        |key: &str| plain(key).map(|desktops| desktops.split(';').any(|desktop| DESKTOP_NAMES.contains(&desktop)));
    let is_hidden = is_true("NoDisplay")
        || is_true("Hidden")
        || names_us("OnlyShowIn") == Some(false)
        || names_us("NotShowIn") == Some(true)
        || plain("TryExec").is_some_and(|program| !is_in_path(program));
    if is_hidden || plain("Type") != Some("Application") {
        return None;
    }
    let mut command = split_command(plain("Exec")?);
    if command.is_empty() {
        return None;
    }
    if is_true("Terminal") {
        let (terminal, option) = TERMINALS.iter().find(|(terminal, _)| is_in_path(terminal))?;
        command.splice(0..0, [(*terminal).to_owned(), (*option).to_owned()]);
    }
    let words = ["GenericName", "Keywords", "Comment"];
    let keywords: Vec<&str> = words.iter().filter_map(|key| translated(key)).collect();
    Some(App {
        id: id.to_owned(),
        name: translated("Name")?.to_owned(),
        icon: plain("Icon").unwrap_or(FALLBACK_ICON).to_owned(),
        command,
        keywords: keywords.join(" ").to_lowercase(),
        window_class: plain("StartupWMClass").map(str::to_owned),
    })
}

/// Returns the language names to look for, such as de_AT and de.
fn languages() -> Vec<String> {
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|name| env::var(name).ok().filter(|value| !value.is_empty()))
        .unwrap_or_default();
    let full = locale.split('.').next().unwrap_or_default();
    let short = full.split('_').next().unwrap_or_default();
    [full, short]
        .iter()
        .filter(|name| !name.is_empty())
        .map(|name| (*name).to_owned())
        .collect()
}

/// Collects the entry files below a folder with the names the standard gives them.
fn entry_files(folder: &Path, prefix: &str, found: &mut Vec<(String, std::path::PathBuf)>) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            entry_files(&path, &format!("{prefix}{name}-"), found);
        } else if let Some(id) = name.strip_suffix(".desktop") {
            found.push((format!("{prefix}{id}"), path));
        }
    }
}

/// How well an application fits a search, lower being better.
fn rank(app: &App, query: &str) -> Option<u8> {
    let name = app.name.to_lowercase();
    if name.starts_with(query) {
        Some(0)
    } else if name.split_whitespace().any(|word| word.starts_with(query)) {
        Some(1)
    } else if name.contains(query) {
        Some(2)
    } else if app.keywords.contains(query) {
        Some(3)
    } else {
        None
    }
}

pub struct AppSystem {
    apps: Vec<App>,
}

impl AppSystem {
    /// Reads every installed application, sorted by name.
    pub fn load() -> Self {
        let languages = languages();
        let mut seen = HashSet::new();
        let mut apps = Vec::new();
        for folder in data_folders() {
            let mut files = Vec::new();
            entry_files(&folder.join("applications"), "", &mut files);
            for (id, path) in files {
                // An entry in an earlier folder replaces later ones, even when it hides the application.
                if !seen.insert(id.clone()) {
                    continue;
                }
                let app = fs::read_to_string(&path)
                    .ok()
                    .and_then(|text| parse_entry(&id, &text, &languages));
                apps.extend(app);
            }
        }
        Self::from_apps(apps)
    }

    fn from_apps(mut apps: Vec<App>) -> Self {
        apps.sort_by_key(|app| app.name.to_lowercase());
        Self { apps }
    }

    pub fn apps(&self) -> &[App] {
        &self.apps
    }

    pub fn position(&self, id: &str) -> Option<usize> {
        self.apps.iter().position(|app| app.id == id)
    }

    /// Finds the application a window belongs to.
    pub fn of_window(&self, app_id: &str) -> Option<usize> {
        if app_id.is_empty() {
            return None;
        }
        let matches = |app: &App| {
            app.id.eq_ignore_ascii_case(app_id)
                || app
                    .window_class
                    .as_ref()
                    .is_some_and(|class| class.eq_ignore_ascii_case(app_id))
        };
        // Older programs report the name of their program file.
        let runs_as = |app: &App| {
            let program = app.command.first().map(Path::new).and_then(Path::file_name);
            program.is_some_and(|name| name.eq_ignore_ascii_case(app_id))
        };
        self.apps
            .iter()
            .position(matches)
            .or_else(|| self.apps.iter().position(runs_as))
    }

    /// Returns the applications that fit a search, best first.
    pub fn search(&self, query: &str) -> Vec<usize> {
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return Vec::new();
        }
        let mut found: Vec<(u8, usize)> = self
            .apps
            .iter()
            .enumerate()
            .filter_map(|(index, app)| Some((rank(app, &query)?, index)))
            .collect();
        found.sort_unstable();
        found.into_iter().map(|(_, index)| index).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENTRY: &str = "[Desktop Entry]\nType=Application\nName=Files\nName[de]=Dateien\n\
        Exec=nautilus --new-window %U\nIcon=files\nKeywords=folder;\n[Desktop Action x]\nName=Other\n";

    fn app(name: &str, keywords: &str) -> App {
        App {
            id: name.to_lowercase(),
            name: name.to_owned(),
            keywords: keywords.to_owned(),
            ..App::default()
        }
    }

    #[test]
    fn file_placeholders_are_dropped() {
        let app = parse_entry("files", ENTRY, &[]).expect("the entry is valid");
        assert_eq!(app.command, ["nautilus", "--new-window"]);
        assert_eq!(app.name, "Files");
    }

    #[test]
    fn names_follow_the_language() {
        let languages = ["de_AT".to_owned(), "de".to_owned()];
        let app = parse_entry("files", ENTRY, &languages).expect("the entry is valid");
        assert_eq!(app.name, "Dateien");
    }

    #[test]
    fn hidden_and_foreign_entries_are_skipped() {
        let hidden = ENTRY.replace("Icon=files", "NoDisplay=true");
        let foreign = ENTRY.replace("Icon=files", "OnlyShowIn=KDE;");
        let ours = ENTRY.replace("Icon=files", "OnlyShowIn=GNOME;KDE;");
        assert!(parse_entry("files", &hidden, &[]).is_none());
        assert!(parse_entry("files", &foreign, &[]).is_none());
        assert!(parse_entry("files", &ours, &[]).is_some());
    }

    #[test]
    fn quoted_arguments_stay_together() {
        assert_eq!(
            split_command(r#""/opt/My App/run" --name "a \"b\"" 100%% %f"#),
            ["/opt/My App/run", "--name", "a \"b\"", "100%"]
        );
    }

    #[test]
    fn windows_are_found_by_id_before_program_name() {
        let runs = |name: &str, program: &str| App {
            command: vec![program.to_owned()],
            ..app(name, "")
        };
        let system = AppSystem::from_apps(vec![
            runs("Other", "editor"),
            runs("Editor", "/usr/bin/gnome-text-editor"),
        ]);
        assert_eq!(system.of_window("editor"), Some(0));
        assert_eq!(system.of_window("gnome-text-editor"), Some(0));
        assert_eq!(system.of_window("unknown"), None);
    }

    #[test]
    fn names_rank_above_keywords() {
        let system = AppSystem::from_apps(vec![app("Terminal", ""), app("Text Editor", ""), app("Notes", "text")]);
        let names: Vec<&str> = system
            .search("te")
            .into_iter()
            .map(|index| system.apps()[index].name.as_str())
            .collect();
        assert_eq!(names, ["Terminal", "Text Editor", "Notes"]);
        assert!(system.search("  ").is_empty());
    }
}
