//! Asks for the password of an administrator when a program needs more rights.

mod agent;
mod dialog;
mod helper;
mod login_rules;

use std::{
    collections::VecDeque,
    io,
    sync::{Arc, mpsc::Receiver},
};

use rmutter::{KeyPress, Texture};
use rtk::Size;

use self::{
    agent::{AgentEvent, PermissionRequest},
    dialog::{Content, PermissionDialog},
    helper::HelperPlaces,
};
use crate::{
    dialog_parts::{self, Spoken},
    painter::{Cached, Look, Painter},
    scene::Scene,
    targets::Target,
};

/// Lets other threads tell the desktop that something happened.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

pub struct Permissions {
    events: Receiver<AgentEvent>,
    wake: Wake,
    places: HelperPlaces,
    waiting: VecDeque<PermissionRequest>,
    dialog: Option<PermissionDialog>,
    picture: Cached<Content>,
}

impl Permissions {
    pub fn start(wake: Wake) -> io::Result<Self> {
        let events = agent::start(wake.clone())?;
        Ok(Self::new(events, HelperPlaces::default(), wake))
    }

    fn new(events: Receiver<AgentEvent>, places: HelperPlaces, wake: Wake) -> Self {
        Self {
            events,
            wake,
            places,
            waiting: VecDeque::new(),
            dialog: None,
            picture: Cached::default(),
        }
    }

    pub fn is_open(&self) -> bool {
        self.dialog.is_some()
    }

    /// Follows polkit and returns whether a new question opened, which only happens when there is room for one.
    pub fn follow(&mut self, has_room: bool) -> bool {
        while let Ok(event) = self.events.try_recv() {
            match event {
                AgentEvent::Asked(request) => self.waiting.push_back(request),
                AgentEvent::Withdrawn(cookie) => {
                    self.waiting.retain(|request| request.cookie != cookie);
                    self.dialog.take_if(|dialog| dialog.is_for(&cookie));
                }
                AgentEvent::Forgotten => {
                    self.waiting.clear();
                    self.dialog = None;
                }
            }
        }
        if self.dialog.as_mut().is_some_and(PermissionDialog::follow) {
            self.finish(true);
        }
        if self.is_open() || !has_room {
            return false;
        }
        let next = self.waiting.pop_front();
        self.dialog = next.map(|request| PermissionDialog::new(request, self.places.clone(), self.wake.clone()));
        self.is_open()
    }

    fn finish(&mut self, is_allowed: bool) {
        if let Some(dialog) = self.dialog.take() {
            dialog.finish(is_allowed);
            // The next request may wait already.
            (self.wake)();
        }
    }

    pub fn cancel(&mut self) {
        self.finish(false);
    }

    pub fn confirm(&mut self) {
        if let Some(dialog) = &mut self.dialog {
            dialog.confirm();
        }
    }

    pub fn key(&mut self, press: KeyPress) {
        if let Some(dialog) = &mut self.dialog {
            dialog.key(press);
        }
    }

    /// Removes what was typed, for when the user may be gone.
    pub fn forget_typed(&mut self) {
        if let Some(dialog) = &mut self.dialog {
            dialog.forget_typed();
        }
    }

    /// Returns what the open question says.
    pub fn spoken(&self, look: Look, is_caps_lock_on: bool) -> Option<Spoken> {
        self.dialog.as_ref().map(|dialog| dialog.spoken(look, is_caps_lock_on))
    }

    pub fn paint(
        &mut self,
        screen: Size,
        (hovered, is_caps_lock_on): (Option<Target>, bool),
        shade: &Texture,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        let Some(dialog) = &self.dialog else {
            return;
        };
        let content = dialog.content(painter.look, hovered, is_caps_lock_on);
        let texture = self.picture.get(content, |content| dialog::draw(content, painter));
        dialog_parts::place(&texture, dialog::SIZE, screen, shade, scene);
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::mpsc::{Sender, channel},
        time::{Duration, Instant},
    };

    use futures::channel::oneshot;
    use rlibadwaita::ColorScheme;
    use rmutter::Keysym;

    use super::*;
    use crate::{painter::Look, test_program::TestProgram};

    const WAIT: Duration = Duration::from_secs(5);

    /// Accepts only the word "open" and wants the same cookie each time.
    const ASKING: &str = r#"read -r cookie
[ "$1 $cookie" = "root first" ] || exit 1
echo "PAM_PROMPT_ECHO_OFF Password: "
read -r word || exit 1
[ "$word" = open ] && echo SUCCESS && exit 0
echo "PAM_ERROR_MSG Wrong\nword"
echo FAILURE"#;

    struct Desk {
        permissions: Permissions,
        events: Sender<AgentEvent>,
        wakes: Receiver<()>,
        /// Kept until the test is over.
        _program: TestProgram,
    }

    fn desk(name: &str, script: &str) -> Desk {
        let program = TestProgram::new(name, script);
        let places = HelperPlaces {
            socket: "/nonexistent/socket".into(),
            programs: vec![program.to_path_buf()],
            rules: Vec::new(),
        };
        let (events, received) = channel();
        let (waker, wakes) = channel();
        let wake: Wake = Arc::new(move || waker.send(()).unwrap_or_default());
        Desk {
            permissions: Permissions::new(received, places, wake),
            events,
            wakes,
            _program: program,
        }
    }

    impl Desk {
        fn ask(&mut self, cookie: &str) -> oneshot::Receiver<bool> {
            let (request, decision) = PermissionRequest::for_test(cookie);
            self.events
                .send(AgentEvent::Asked(request))
                .expect("the desktop listens");
            self.permissions.follow(true);
            decision
        }

        /// Follows the helper until the question looks as expected or is gone.
        fn wait(&mut self, is_reached: impl Fn(Option<&Content>) -> bool) {
            let end = Instant::now() + WAIT;
            let look = Look {
                scheme: ColorScheme::Dark,
                accent: rlibadwaita::Accent::default(),
                scale: 1.0,
            };
            loop {
                let content = self.permissions.dialog.as_ref();
                let content = content.map(|dialog| dialog.content(look, None, false));
                if is_reached(content.as_ref()) {
                    return;
                }
                let left = end.saturating_duration_since(Instant::now());
                let has_news = self.wakes.recv_timeout(left).is_ok();
                assert!(
                    has_news,
                    "the helper stayed silent with the note {:?}",
                    content.map(|content| content.note().to_owned())
                );
                self.permissions.follow(true);
            }
        }

        fn type_word(&mut self, word: &str) {
            for character in word.chars() {
                self.permissions.key(KeyPress {
                    key: Keysym::a,
                    character: Some(character),
                });
            }
            self.permissions.confirm();
        }
    }

    #[test]
    fn a_wrong_password_asks_again_and_the_right_one_allows() {
        let mut desk = desk("asking", ASKING);
        let mut decision = desk.ask("first");
        desk.wait(|content| content.is_some_and(|content| content.is_asking("Password")));
        desk.type_word("shut");
        desk.wait(|content| {
            content.is_some_and(|content| content.is_asking("Password") && content.note() == "Wrong word")
        });
        assert_eq!(decision.try_recv(), Ok(None), "the program still waits");
        desk.type_word("open");
        desk.wait(|content| content.is_none());
        assert_eq!(decision.try_recv(), Ok(Some(true)));
    }

    #[test]
    fn a_cancelled_question_never_counts_as_a_wrong_password() {
        let mut desk = desk("patient", ASKING);
        let rules = TestProgram::new("patient-rules", "");
        let folder = rules.with_extension("folder");
        std::fs::create_dir_all(&folder).expect("the folder can be made");
        std::fs::write(folder.join("polkit-1"), "auth required pam_unix.so").expect("the file can be written");
        desk.permissions.places.rules = vec![folder.clone()];
        let mut decision = desk.ask("first");
        desk.wait(|content| content.is_some_and(|content| content.is_asking("Password")));
        let has_helper = |desk: &Desk| {
            desk.permissions
                .dialog
                .as_ref()
                .is_some_and(PermissionDialog::has_helper)
        };
        assert!(!has_helper(&desk), "the helper would count that it got no answer");
        desk.type_word("shut");
        assert!(has_helper(&desk));
        desk.wait(|content| {
            content.is_some_and(|content| content.is_asking("Password") && content.note() == "Wrong word")
        });
        assert!(!has_helper(&desk));
        desk.type_word("open");
        desk.wait(|content| content.is_none());
        assert_eq!(decision.try_recv(), Ok(Some(true)));
        std::fs::remove_dir_all(folder).expect("the folder is ours");
    }

    #[test]
    fn a_helper_that_cannot_ask_is_not_started_again() {
        let mut desk = desk("broken", "exit 1");
        let mut decision = desk.ask("first");
        desk.wait(|content| content.is_some_and(|content| content.note() == "The password cannot be checked."));
        assert!(!desk.permissions.follow(true));
        desk.permissions.cancel();
        assert_eq!(decision.try_recv(), Ok(Some(false)));
    }

    #[test]
    fn questions_wait_for_each_other_and_can_be_withdrawn() {
        let mut desk = desk("queue", ASKING);
        let mut first = desk.ask("first");
        let mut second = desk.ask("second");
        let mut third = desk.ask("third");
        for cookie in ["second", "first"] {
            let event = AgentEvent::Withdrawn(cookie.to_owned());
            desk.events.send(event).expect("the desktop listens");
        }
        assert!(desk.permissions.follow(true), "the third question opens");
        assert!(first.try_recv().is_err(), "a dropped request counts as refused");
        assert!(second.try_recv().is_err());
        assert_eq!(third.try_recv(), Ok(None));
    }

    #[test]
    fn a_question_waits_until_there_is_room() {
        let mut desk = desk("room", ASKING);
        let (request, _decision) = PermissionRequest::for_test("first");
        desk.events
            .send(AgentEvent::Asked(request))
            .expect("the desktop listens");
        assert!(!desk.permissions.follow(false));
        assert!(!desk.permissions.is_open());
        assert!(desk.permissions.follow(true));
    }
}
