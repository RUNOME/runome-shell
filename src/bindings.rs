//! Gives the shortcuts of the settings to the compositor.

use rmutter::{Bindings, BoundAction, KeyChord};
use runome_settings_daemon::{
    Settings,
    shortcuts::{Combination, Owner, actions},
};
use tracing::warn;

fn chord(keys: &str) -> Option<KeyChord> {
    let keys: Combination = keys.parse().ok()?;
    Some(KeyChord {
        has_super: keys.has_super,
        has_ctrl: keys.has_ctrl,
        has_alt: keys.has_alt,
        has_shift: keys.has_shift,
        key: KeyChord::find_key(&keys.key)?,
    })
}

/// Returns the shortcuts that differ from the usual ones.
pub fn bindings(settings: &Settings) -> Bindings {
    let own = settings.own_shortcuts.iter().enumerate();
    let own = own.map(|(place, own)| (own.keys.clone(), Owner::Command(place)));
    let changed = || {
        let is_changed = |id: &str| settings.changed_shortcuts.iter().any(|changed| changed.action == id);
        actions().filter(move |action| is_changed(action.id))
    };
    let named = changed().flat_map(|action| {
        let keys = settings.keys_of(action).into_iter();
        keys.map(|keys| (keys, Owner::Action(action.id)))
    });
    let mut chords = Vec::new();
    for (keys, owner) in own.chain(named).filter(|(keys, _)| !keys.is_empty()) {
        let Some(chord) = chord(&keys) else {
            warn!(keys, "This keyboard has no such key, so the shortcut does nothing");
            continue;
        };
        let action = match owner {
            Owner::Action(id) => BoundAction::Named(id.to_owned()),
            Owner::Command(place) => BoundAction::Command(place),
        };
        chords.push((chord, action));
    }
    Bindings {
        chords,
        changed: changed().map(|action| action.id.to_owned()).collect(),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use rmutter::{action_names, usual_action};

    use super::*;

    #[test]
    fn settings_and_compositor_know_the_same_actions() {
        let shown: BTreeSet<_> = actions().map(|action| action.id).collect();
        let done: BTreeSet<_> = action_names().collect();
        assert_eq!(shown, done);
    }

    #[test]
    fn the_usual_keys_in_the_settings_do_what_they_say() {
        for action in actions() {
            for keys in action.keys {
                let found = chord(keys).and_then(usual_action);
                assert_eq!(found, Some(action.id), "{keys}");
            }
        }
    }

    #[test]
    fn only_changes_reach_the_compositor() {
        let mut settings = Settings::default();
        assert_eq!(bindings(&settings), Bindings::default());
        settings.set_shortcut(&Owner::Action("show-desktop"), "Super+l");
        let bindings = bindings(&settings);
        assert_eq!(bindings.chords.len(), 1);
        assert_eq!(bindings.changed, ["show-desktop", "lock"]);
    }
}
