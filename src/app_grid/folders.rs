//! Groups of applications that share one place in the grid.

use rtk::apps::{App, AppSystem};
use runome_settings_daemon::AppFolder;

const PLAIN_NAME: &str = "New Folder";
/// Names for folders by the kind of application, from the closest to the widest kind.
const NAMES: [(&str, &str); 9] = [
    ("Game", "Games"),
    ("Office", "Office"),
    ("Graphics", "Graphics"),
    ("AudioVideo", "Sound & Video"),
    ("Education", "Education"),
    ("Development", "Programming"),
    ("Network", "Internet"),
    ("System", "System"),
    ("Utility", "Utilities"),
];

/// Something with its own place in the grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GridItem {
    Folder(usize),
    App(usize),
}

/// Returns the installed applications of a folder.
pub fn members(apps: &AppSystem, folder: &AppFolder) -> Vec<usize> {
    folder.apps.iter().filter_map(|id| apps.position(id)).collect()
}

/// Lists the folders and then the applications outside of them.
pub fn items(apps: &AppSystem, folders: &[AppFolder]) -> Vec<GridItem> {
    let is_loose = |app: &App| !folders.iter().any(|folder| folder.apps.contains(&app.id));
    let filled = (0..folders.len()).filter(|index| !members(apps, &folders[*index]).is_empty());
    let loose = apps.apps().iter().enumerate().filter(|(_, app)| is_loose(app));
    filled
        .map(GridItem::Folder)
        .chain(loose.map(|(index, _)| GridItem::App(index)))
        .collect()
}

/// Returns a name that fits both applications.
fn shared_name(first: &App, second: &App) -> &'static str {
    let is_shared = |kind: &str| {
        [first, second]
            .iter()
            .all(|app| app.categories.iter().any(|own| own == kind))
    };
    NAMES
        .iter()
        .find(|(kind, _)| is_shared(kind))
        .map_or(PLAIN_NAME, |(_, name)| name)
}

/// Takes an application out of its folder, which ends an empty folder.
pub fn take_out(folders: &mut Vec<AppFolder>, id: &str) {
    for folder in folders.iter_mut() {
        folder.apps.retain(|other| other != id);
    }
    folders.retain(|folder| !folder.apps.is_empty());
}

/// Puts an application into a folder, or into a new one with another application.
pub fn put(folders: &mut Vec<AppFolder>, apps: &AppSystem, app: usize, onto: GridItem) {
    let moved = &apps.apps()[app];
    match onto {
        GridItem::App(other) if other != app => {
            let other = &apps.apps()[other];
            take_out(folders, &moved.id);
            take_out(folders, &other.id);
            folders.push(AppFolder {
                name: shared_name(moved, other).to_owned(),
                apps: vec![other.id.clone(), moved.id.clone()],
            });
        }
        GridItem::Folder(index) if !folders[index].apps.contains(&moved.id) => {
            folders[index].apps.push(moved.id.clone());
            let (before, rest) = folders.split_at_mut(index);
            let others = before.iter_mut().chain(rest.iter_mut().skip(1));
            for folder in others {
                folder.apps.retain(|id| *id != moved.id);
            }
            folders.retain(|folder| !folder.apps.is_empty());
        }
        GridItem::App(_) | GridItem::Folder(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn system() -> AppSystem {
        let app = |id: &str, kinds: &[&str]| {
            let mut app = App::named(id, id);
            app.categories = kinds.iter().map(|kind| (*kind).to_owned()).collect();
            app
        };
        AppSystem::from_apps(vec![
            app("chess", &["Game"]),
            app("go", &["Game", "Utility"]),
            app("mail", &["Network"]),
        ])
    }

    #[test]
    fn two_applications_make_a_folder_named_after_what_they_share() {
        let (apps, mut folders) = (system(), Vec::new());
        put(&mut folders, &apps, 1, GridItem::App(0));
        assert_eq!(
            (folders[0].name.as_str(), members(&apps, &folders[0])),
            ("Games", vec![0, 1])
        );
        assert_eq!(items(&apps, &folders), [GridItem::Folder(0), GridItem::App(2)]);
        put(&mut folders, &apps, 0, GridItem::App(2));
        assert_eq!(folders.len(), 2);
        assert_eq!((folders[1].name.as_str(), folders[0].apps.len()), (PLAIN_NAME, 1));
    }

    #[test]
    fn an_application_is_only_in_one_folder() {
        let (apps, mut folders) = (system(), Vec::new());
        put(&mut folders, &apps, 1, GridItem::App(0));
        put(&mut folders, &apps, 2, GridItem::Folder(0));
        put(&mut folders, &apps, 2, GridItem::Folder(0));
        assert_eq!(folders[0].apps, ["chess", "go", "mail"]);
        for id in ["chess", "go", "mail"] {
            take_out(&mut folders, id);
        }
        assert!(folders.is_empty());
    }

    #[test]
    fn folders_without_installed_applications_are_not_shown() {
        let folder = AppFolder {
            name: "Old".to_owned(),
            apps: vec!["gone".to_owned()],
        };
        assert!(!items(&system(), &[folder]).contains(&GridItem::Folder(0)));
    }
}
