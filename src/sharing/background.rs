//! Asks whether programs without a window may keep running, and says which programs have windows.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};

use futures::channel::oneshot;
use jiff::Timestamp;
use rmutter::Compositor;
use rtk::apps::AppSystem;
use serde::Serialize;
use zbus::{ObjectServer, OwnedObjectPath, Type, Variant, as_variant::optional, object_server::SignalEmitter};

use super::portal::{CHOSEN, PortalLink, Reporter, SharingEvent, answered};
use crate::notifications::{self, Action, Notification, Urgency};

const ALLOW: &str = "allow";
const FORBID: &str = "forbid";
/// The number of the first message, which programs never reach because theirs count up from one.
const FIRST_NOTIFICATION_ID: u32 = u32::MAX - 1;

/// What a program does, in the numbers of the portal, where one without a window is not listed.
const HAS_WINDOW: u32 = 1;
const IS_ACTIVE: u32 = 2;

/// What the user decided, in the numbers of the portal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Choice {
    Forbid = 0,
    Allow = 1,
    AllowThisTime = 2,
}

/// A program that runs without a window until the user decides about it.
#[derive(Debug)]
pub struct BackgroundRequest {
    pub app_id: String,
    pub name: String,
    pub answer: oneshot::Sender<Choice>,
}

/// The state of every program that has a window.
pub(super) type AppStates = HashMap<String, u32>;

/// Adds a window to what is known about programs, under each name its program has.
fn add_window(states: &mut AppStates, names: impl IntoIterator<Item = String>, is_active: bool) {
    let state = if is_active { IS_ACTIVE } else { HAS_WINDOW };
    for name in names.into_iter().filter(|name| !name.is_empty()) {
        let known = states.entry(name).or_insert(state);
        *known = state.max(*known);
    }
}

#[derive(Default)]
pub struct Background {
    waiting: Vec<(u32, BackgroundRequest)>,
    /// The program of each window and whether the window is in use, as the portal knows them.
    windows: Vec<(String, bool)>,
    states: Arc<Mutex<AppStates>>,
}

impl Background {
    /// Returns what the portal reads the state of programs from.
    pub(super) fn states(&self) -> Arc<Mutex<AppStates>> {
        self.states.clone()
    }

    /// Tells the portal when windows of programs opened, closed or came to the front.
    pub(super) fn follow_windows(&mut self, compositor: &Compositor, apps: &AppSystem, portal: &PortalLink) {
        let focused = compositor.focused_window();
        let windows: Vec<_> = compositor
            .windows()
            .map(|window| (window.app_id(), focused == Some(window.id())))
            .collect();
        if windows == self.windows {
            return;
        }
        let mut states = AppStates::new();
        for (app_id, is_active) in &windows {
            let app = apps.of_window(app_id).map(|index| apps.apps()[index].id.clone());
            add_window(&mut states, app.into_iter().chain([app_id.clone()]), *is_active);
        }
        *self.states.lock().unwrap_or_else(PoisonError::into_inner) = states;
        self.windows = windows;
        portal.apps_changed();
    }

    /// Keeps a request and returns the message that asks the user.
    pub(super) fn ask(&mut self, request: BackgroundRequest, icon: String) -> Notification {
        let is_used = |id: &u32| self.waiting.iter().any(|(other, _)| other == id);
        let id = (0..=FIRST_NOTIFICATION_ID)
            .rev()
            .find(|id| !is_used(id))
            .unwrap_or(FIRST_NOTIFICATION_ID);
        let action = |key: &str, label: &str| Action {
            key: key.to_owned(),
            label: label.to_owned(),
        };
        let name = notifications::limited(&request.name);
        let notification = Notification {
            id,
            app_name: name.clone(),
            app_id: Some(request.app_id.clone()),
            icon,
            image: None,
            title: format!("{name} Runs in the Background"),
            body: "It has no open window. It is closed if you do not allow this.".to_owned(),
            actions: vec![action(FORBID, "Don't Allow"), action(ALLOW, "Allow")],
            urgency: Urgency::Normal,
            is_transient: false,
            is_resident: false,
            arrived: Timestamp::now(),
        };
        self.waiting.push((id, request));
        notification
    }

    /// Returns the messages of programs that no longer wait for an answer.
    pub fn outdated(&self) -> Vec<u32> {
        let is_over = |request: &BackgroundRequest| request.answer.is_canceled();
        let outdated = self.waiting.iter().filter(|(_, request)| is_over(request));
        outdated.map(|(id, _)| *id).collect()
    }

    /// Takes the answer of the user, where a message that is closed without one lets the program run this time.
    pub fn answer(&mut self, id: u32, action: Option<&str>) {
        let Some(index) = self.waiting.iter().position(|(other, _)| *other == id) else {
            return;
        };
        let (_, request) = self.waiting.swap_remove(index);
        let choice = match action {
            Some(FORBID) => Choice::Forbid,
            Some(ALLOW) => Choice::Allow,
            _ => Choice::AllowThisTime,
        };
        // A program that ended meanwhile needs no answer.
        request.answer.send(choice).unwrap_or_default();
    }
}

#[derive(Debug, Serialize, Type)]
#[zbus(signature = "a{sv}")]
struct ChoiceResults {
    #[serde(with = "optional")]
    result: Option<u32>,
}

pub(super) struct BackgroundPortal {
    pub reporter: Reporter,
    pub states: Arc<Mutex<AppStates>>,
}

#[zbus::interface(name = "org.freedesktop.impl.portal.Background")]
impl BackgroundPortal {
    fn get_app_state(&self) -> HashMap<String, Variant<'static>> {
        let states = self.states.lock().unwrap_or_else(PoisonError::into_inner);
        states
            .iter()
            .map(|(app, state)| (app.clone(), Variant::from(*state)))
            .collect()
    }

    async fn notify_background(
        &self,
        handle: OwnedObjectPath,
        app_id: &str,
        name: &str,
        #[zbus(object_server)] server: &ObjectServer,
    ) -> zbus::fdo::Result<(u32, ChoiceResults)> {
        let (answer, choice) = oneshot::channel();
        self.reporter.report(SharingEvent::BackgroundAsked(BackgroundRequest {
            app_id: app_id.to_owned(),
            name: if name.is_empty() { app_id } else { name }.to_owned(),
            answer,
        }));
        let choice = answered(server, &handle, &self.reporter.wake, choice).await?;
        let result = Some(choice.unwrap_or(Choice::AllowThisTime) as u32);
        Ok((CHOSEN, ChoiceResults { result }))
    }

    #[zbus(signal)]
    pub async fn running_applications_changed(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(background: &mut Background) -> (u32, oneshot::Receiver<Choice>) {
        let (answer, choice) = oneshot::channel();
        let request = BackgroundRequest {
            app_id: "org.example.Mail".to_owned(),
            name: "Mail".to_owned(),
            answer,
        };
        (background.ask(request, String::new()).id, choice)
    }

    #[test]
    fn only_a_clear_no_stops_a_program() {
        let mut background = Background::default();
        for (action, expected) in [
            (Some(FORBID), Choice::Forbid),
            (Some(ALLOW), Choice::Allow),
            (Some(notifications::DEFAULT_ACTION), Choice::AllowThisTime),
            (None, Choice::AllowThisTime),
        ] {
            let (id, mut choice) = asked(&mut background);
            background.answer(id, action);
            assert_eq!(choice.try_recv(), Ok(Some(expected)));
        }
    }

    #[test]
    fn every_program_has_its_own_message() {
        let mut background = Background::default();
        let (first, choice) = asked(&mut background);
        let (second, _still_waits) = asked(&mut background);
        assert_ne!(first, second);
        drop(choice);
        assert_eq!(background.outdated(), [first]);
        background.answer(first, None);
        assert!(background.outdated().is_empty());
    }

    #[test]
    fn a_program_is_as_active_as_its_most_active_window() {
        let mut states = AppStates::new();
        let names = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>();
        add_window(&mut states, names(&["org.example.Mail", "mail"]), true);
        add_window(&mut states, names(&["org.example.Mail", ""]), false);
        assert_eq!(states.get("org.example.Mail"), Some(&IS_ACTIVE));
        assert_eq!(states.len(), 2);
    }
}
