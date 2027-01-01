//! What happens on the login screen, without drawing it.

use rdm::messages::{Account, Desktop, FromGreeter, TimedLogin, ToGreeter};
use rmutter::{KeyPress, Keysym};
use zeroize::Zeroizing;

use crate::{prompt::Entered, typing};

/// After more wrong answers than this the login starts over.
const MAX_FAILURES: u32 = 3;

#[derive(Clone, Debug, PartialEq)]
pub enum Stage {
    /// The user picks an account, where the place after the last one is for other names.
    Choosing,
    /// The user types the name of an account that is not listed.
    Naming,
    /// The login manager works.
    Waiting,
    /// The login rules want to know something.
    Asking { text: String, is_secret: bool },
    /// The login worked, so the screen closes.
    Done,
}

pub struct Conversation {
    pub stage: Stage,
    pub accounts: Vec<Account>,
    pub desktops: Vec<Desktop>,
    last_desktops: Vec<(String, String)>,
    /// The place in the list of accounts.
    pub selected: usize,
    /// The place in the list of desktops.
    pub desktop: usize,
    /// Whether the user chose the desktop, which then counts more than the last one of an account.
    is_desktop_chosen: bool,
    pub message: String,
    /// The account that logs in.
    account: String,
    typed: Zeroizing<String>,
    /// Whether a secret can be read on the screen.
    is_revealed: bool,
    has_answered: bool,
    /// How many answers in a row were wrong.
    failures: u32,
    /// Who is logged in when nobody does anything.
    pub timed_login: Option<TimedLogin>,
}

impl Conversation {
    pub fn new() -> Self {
        Self {
            stage: Stage::Waiting,
            accounts: Vec::new(),
            desktops: Vec::new(),
            last_desktops: Vec::new(),
            selected: 0,
            desktop: 0,
            is_desktop_chosen: false,
            message: String::new(),
            account: String::new(),
            typed: typing::empty_text(),
            is_revealed: false,
            has_answered: false,
            failures: 0,
            timed_login: None,
        }
    }

    /// Returns the name over the field.
    pub fn title(&self) -> String {
        match (&self.stage, self.known_account()) {
            (Stage::Naming, _) => String::new(),
            (_, Some(account)) => account.full_name.clone(),
            (_, None) => self.account.clone(),
        }
    }

    /// Returns the account that logs in, if it is in the list.
    pub fn known_account(&self) -> Option<&Account> {
        let is_naming = self.stage == Stage::Naming;
        let mut accounts = self.accounts.iter().filter(|_| !is_naming);
        accounts.find(|account| account.name == self.account)
    }

    /// Returns whether the user can choose what starts, which a desktop that runs already has settled.
    pub fn can_choose_desktop(&self) -> bool {
        let is_running = self.known_account().is_some_and(|account| account.is_logged_in);
        matches!(self.stage, Stage::Asking { .. }) && self.desktops.len() > 1 && !is_running
    }

    /// Returns whether the answer is a secret.
    pub fn is_secret(&self) -> bool {
        matches!(self.stage, Stage::Asking { is_secret: true, .. })
    }

    pub fn toggle_reveal(&mut self) {
        self.is_revealed = !self.is_revealed;
    }

    /// Returns whether the user can type an answer.
    pub fn is_asking(&self) -> bool {
        matches!(self.stage, Stage::Naming | Stage::Asking { .. })
    }

    /// Returns what the empty field says and what is in it.
    pub fn field(&self) -> (String, Entered) {
        let text = || Entered::Text(self.typed.to_string());
        match &self.stage {
            Stage::Naming => ("Username".to_owned(), text()),
            Stage::Asking { text, is_secret: true } if !self.is_revealed => {
                (text.clone(), Entered::Dots(self.typed.chars().count()))
            }
            Stage::Asking { text: hint, .. } => (hint.clone(), text()),
            Stage::Waiting | Stage::Choosing | Stage::Done => ("Checking…".to_owned(), Entered::Dots(0)),
        }
    }

    /// Reacts to the login manager and returns the answer to it, if there is one.
    pub fn told(&mut self, message: ToGreeter) -> Option<FromGreeter> {
        match message {
            ToGreeter::Choices {
                accounts,
                desktops,
                last_account,
                last_desktops,
                timed_login,
            } => {
                self.timed_login = timed_login;
                let place = accounts
                    .iter()
                    .position(|account| Some(&account.name) == last_account.as_ref());
                self.selected = place.unwrap_or(0);
                (self.accounts, self.desktops, self.last_desktops) = (accounts, desktops, last_desktops);
                self.go_back();
                self.follow_account();
            }
            ToGreeter::Ask { text, is_secret } => {
                self.typed = typing::empty_text();
                self.stage = Stage::Asking { text, is_secret };
            }
            ToGreeter::Tell(text) => self.message = text,
            ToGreeter::Refused(text) => {
                self.message = text;
                self.failures += 1;
                if std::mem::take(&mut self.has_answered) && self.failures < MAX_FAILURES {
                    // The next question comes at once, so only the password has to be typed again.
                    return Some(self.begin());
                }
                self.go_back();
            }
            ToGreeter::Welcome => self.stage = Stage::Done,
        }
        None
    }

    fn go_back(&mut self) {
        self.has_answered = false;
        self.is_revealed = false;
        self.failures = 0;
        self.typed = typing::empty_text();
        self.stage = if self.accounts.is_empty() {
            Stage::Naming
        } else {
            Stage::Choosing
        };
    }

    /// Chooses the desktop the selected account used last.
    fn follow_account(&mut self) {
        if self.is_desktop_chosen {
            return;
        }
        let account = self.accounts.get(self.selected).map(|account| &account.name);
        let last = self.last_desktops.iter().find(|(name, _)| Some(name) == account);
        let place = last.and_then(|(_, wanted)| self.desktops.iter().position(|desktop| desktop.id == *wanted));
        self.desktop = place.unwrap_or(0);
    }

    fn begin(&mut self) -> FromGreeter {
        self.stage = Stage::Waiting;
        self.typed = typing::empty_text();
        let desktop = self.desktops.get(self.desktop);
        FromGreeter::Begin {
            account: self.account.clone(),
            desktop: desktop.map(|desktop| desktop.id.clone()).unwrap_or_default(),
        }
    }

    /// Logs in with a place of the list, or asks for a name at the place after the last.
    pub fn choose(&mut self, place: usize) -> Option<FromGreeter> {
        self.selected = place;
        self.message.clear();
        self.follow_account();
        let Some(account) = self.accounts.get(place) else {
            self.stage = Stage::Naming;
            return None;
        };
        self.account = account.name.clone();
        Some(self.begin())
    }

    /// Uses another desktop, for which a login that is under way starts over.
    pub fn use_desktop(&mut self, place: usize) -> Option<FromGreeter> {
        self.desktop = place;
        self.is_desktop_chosen = true;
        let is_under_way = matches!(self.stage, Stage::Asking { .. } | Stage::Waiting);
        (is_under_way && !self.account.is_empty()).then(|| self.begin())
    }

    /// Stops the login and shows the accounts.
    pub fn cancel(&mut self) -> Option<FromGreeter> {
        let was_under_way = matches!(self.stage, Stage::Asking { .. } | Stage::Waiting);
        // The next login may be for somebody else.
        self.is_desktop_chosen = false;
        self.message.clear();
        self.go_back();
        was_under_way.then_some(FromGreeter::Cancel)
    }

    /// Takes what was typed.
    pub fn submit(&mut self) -> Option<FromGreeter> {
        match self.stage {
            Stage::Naming if !self.typed.trim().is_empty() => {
                self.account = self.typed.trim().to_owned();
                self.message.clear();
                Some(self.begin())
            }
            Stage::Asking { .. } => {
                self.message.clear();
                self.has_answered = true;
                self.is_revealed = false;
                self.stage = Stage::Waiting;
                Some(FromGreeter::Answer(typing::take(&mut self.typed)))
            }
            _ => None,
        }
    }

    pub fn key(&mut self, press: KeyPress) -> Option<FromGreeter> {
        match (&self.stage, press.key) {
            (Stage::Done, _) => None,
            (_, Keysym::Escape) => self.cancel(),
            (Stage::Choosing, Keysym::Up | Keysym::ISO_Left_Tab) => {
                self.selected = self.selected.saturating_sub(1);
                self.follow_account();
                None
            }
            (Stage::Choosing, Keysym::Down | Keysym::Tab) => {
                self.selected = (self.selected + 1).min(self.accounts.len());
                self.follow_account();
                None
            }
            (Stage::Choosing, Keysym::Return | Keysym::KP_Enter) => self.choose(self.selected),
            (Stage::Choosing | Stage::Waiting, _) => None,
            (_, Keysym::Return | Keysym::KP_Enter) => self.submit(),
            _ => {
                typing::edit(&mut self.typed, press);
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(key: Keysym) -> KeyPress {
        KeyPress { key, character: None }
    }

    fn type_text(conversation: &mut Conversation, text: &str) {
        for character in text.chars() {
            let press = KeyPress {
                key: Keysym::a,
                character: Some(character),
            };
            assert_eq!(conversation.key(press), None);
        }
    }

    fn started() -> Conversation {
        let mut conversation = Conversation::new();
        let choices = ToGreeter::Choices {
            accounts: ["amy", "zoe"]
                .map(|name| Account {
                    name: name.to_owned(),
                    full_name: name.to_uppercase(),
                    picture: None,
                    is_logged_in: name == "zoe",
                })
                .into(),
            desktops: ["runome", "sway"]
                .map(|id| Desktop {
                    id: id.to_owned(),
                    name: id.to_owned(),
                })
                .into(),
            last_account: Some("zoe".to_owned()),
            last_desktops: vec![("zoe".to_owned(), "sway".to_owned())],
            timed_login: None,
        };
        assert_eq!(conversation.told(choices), None);
        conversation
    }

    fn begin(account: &str, desktop: &str) -> Option<FromGreeter> {
        Some(FromGreeter::Begin {
            account: account.to_owned(),
            desktop: desktop.to_owned(),
        })
    }

    fn password_question() -> ToGreeter {
        ToGreeter::Ask {
            text: "Password".to_owned(),
            is_secret: true,
        }
    }

    #[test]
    fn the_last_account_and_its_desktop_are_ready() {
        let mut conversation = started();
        assert_eq!(conversation.key(press(Keysym::Return)), begin("zoe", "sway"));
        assert_eq!(conversation.title(), "ZOE");
        conversation.key(press(Keysym::Escape));
        conversation.key(press(Keysym::Up));
        assert_eq!(conversation.key(press(Keysym::Return)), begin("amy", "runome"));
    }

    #[test]
    fn a_chosen_desktop_stays_when_the_account_is_chosen() {
        let mut conversation = started();
        assert_eq!(conversation.use_desktop(1), None);
        assert_eq!(conversation.choose(0), begin("amy", "sway"));
        conversation.cancel();
        assert_eq!(conversation.choose(0), begin("amy", "runome"));
    }

    #[test]
    fn a_wrong_password_asks_again() {
        let mut conversation = started();
        conversation.choose(0);
        conversation.told(password_question());
        type_text(&mut conversation, "wröng");
        assert_eq!(conversation.field().1, Entered::Dots(5));
        let answer = conversation.key(press(Keysym::Return));
        assert_eq!(answer, Some(FromGreeter::Answer(Zeroizing::new("wröng".to_owned()))));
        let again = conversation.told(ToGreeter::Refused("No".to_owned()));
        assert_eq!(again, begin("amy", "runome"));
        assert_eq!(conversation.message, "No");
        // Without an answer in between, a broken login rule must not start over forever.
        assert_eq!(conversation.told(ToGreeter::Refused("No".to_owned())), None);
        assert_eq!(conversation.stage, Stage::Choosing);
    }

    #[test]
    fn too_many_wrong_passwords_lead_back_to_the_accounts() {
        let mut conversation = started();
        conversation.choose(0);
        for attempt in 1..=MAX_FAILURES {
            conversation.told(password_question());
            type_text(&mut conversation, "wrong");
            conversation.toggle_reveal();
            assert_eq!(conversation.field().1, Entered::Text("wrong".to_owned()));
            conversation.key(press(Keysym::Return));
            let next = conversation.told(ToGreeter::Refused("No".to_owned()));
            assert_eq!(next.is_some(), attempt < MAX_FAILURES);
            assert!(!conversation.is_revealed);
        }
        assert_eq!(conversation.stage, Stage::Choosing);
        assert_eq!(conversation.message, "No", "the reason stays readable");
    }

    #[test]
    fn a_desktop_that_runs_cannot_be_replaced() {
        let mut conversation = started();
        for (place, can_choose) in [(0, true), (1, false)] {
            conversation.choose(place);
            assert!(!conversation.can_choose_desktop(), "the login manager still works");
            conversation.told(password_question());
            assert_eq!(conversation.can_choose_desktop(), can_choose);
            conversation.cancel();
        }
    }

    #[test]
    fn other_names_can_be_typed() {
        let mut conversation = started();
        conversation.key(press(Keysym::Down));
        assert_eq!(conversation.key(press(Keysym::Return)), None);
        assert_eq!(
            conversation.key(press(Keysym::Return)),
            None,
            "an empty name is not sent"
        );
        type_text(&mut conversation, " bob ");
        assert_eq!(conversation.key(press(Keysym::Return)), begin("bob", "runome"));
        assert_eq!(conversation.title(), "bob");
        conversation.told(password_question());
        assert_eq!(conversation.use_desktop(1), begin("bob", "sway"));
        assert_eq!(conversation.key(press(Keysym::Escape)), Some(FromGreeter::Cancel));
    }
}
