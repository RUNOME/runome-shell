//! Tells polkit that this desktop asks for passwords, and receives its requests.

use std::{
    collections::HashMap,
    io,
    sync::mpsc::{Receiver, Sender, channel},
    thread,
};

use futures::{StreamExt, channel::oneshot};
use nix::unistd::{Uid, User, getuid};
use tracing::{info, warn};
use zbus::{Connection, OwnedVariant, Variant};

use super::Wake;
use crate::login;

const OBJECT_PATH: &str = "/org/runome/PolicyKit1/AuthenticationAgent";
const FALLBACK_LOCALE: &str = "C";

/// A kind of person or session, and what tells it apart.
type Subject<T> = (String, HashMap<String, T>);

/// A program that wants to do something only an administrator may allow.
#[derive(Debug)]
pub struct PermissionRequest {
    pub message: String,
    /// The account whose password is needed.
    pub account: String,
    pub cookie: String,
    answer: oneshot::Sender<bool>,
}

impl PermissionRequest {
    /// Lets the program go on, once the helper told polkit what was decided.
    pub fn finish(self, is_allowed: bool) {
        if self.answer.send(is_allowed).is_err() {
            info!("Nobody waits for the permission anymore");
        }
    }

    #[cfg(test)]
    pub fn for_test(cookie: &str) -> (Self, oneshot::Receiver<bool>) {
        let (answer, decision) = oneshot::channel();
        let request = Self {
            message: "Something needs more rights".to_owned(),
            account: "root".to_owned(),
            cookie: cookie.to_owned(),
            answer,
        };
        (request, decision)
    }
}

#[derive(Debug)]
pub enum AgentEvent {
    Asked(PermissionRequest),
    /// The program with this cookie no longer waits.
    Withdrawn(String),
    /// Polkit ended and forgot all requests.
    Forgotten,
}

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.freedesktop.PolicyKit1.Error")]
enum AgentError {
    Failed(String),
    Cancelled(String),
}

#[zbus::proxy(
    interface = "org.freedesktop.PolicyKit1.Authority",
    default_service = "org.freedesktop.PolicyKit1",
    default_path = "/org/freedesktop/PolicyKit1/Authority"
)]
trait Authority {
    fn register_authentication_agent(
        &self,
        subject: &Subject<Variant<'_>>,
        locale: &str,
        object_path: &str,
    ) -> zbus::Result<()>;
}

struct Service {
    events: Sender<AgentEvent>,
    wake: Wake,
}

impl Service {
    fn report(&self, event: AgentEvent) -> Result<(), AgentError> {
        let sent = self.events.send(event);
        sent.map_err(|_| AgentError::Failed("the desktop is gone".to_owned()))?;
        (self.wake)();
        Ok(())
    }
}

#[zbus::interface(name = "org.freedesktop.PolicyKit1.AuthenticationAgent")]
impl Service {
    async fn begin_authentication(
        &self,
        _action_id: &str,
        message: &str,
        _icon_name: &str,
        _details: HashMap<String, String>,
        cookie: &str,
        identities: Vec<Subject<OwnedVariant>>,
    ) -> Result<(), AgentError> {
        let account = choose_account(&user_ids(&identities), getuid().as_raw())
            .ok_or_else(|| AgentError::Failed("no account may allow this".to_owned()))?;
        let (answer, decision) = oneshot::channel();
        self.report(AgentEvent::Asked(PermissionRequest {
            message: message.to_owned(),
            account,
            cookie: cookie.to_owned(),
            answer,
        }))?;
        // A request that was dropped counts as refused.
        if decision.await.unwrap_or(false) {
            Ok(())
        } else {
            Err(AgentError::Cancelled("the question was closed".to_owned()))
        }
    }

    fn cancel_authentication(&self, cookie: String) -> Result<(), AgentError> {
        self.report(AgentEvent::Withdrawn(cookie))
    }
}

fn user_ids(identities: &[Subject<OwnedVariant>]) -> Vec<u32> {
    identities
        .iter()
        .filter(|(kind, _)| kind == "unix-user")
        .filter_map(|(_, details)| u32::try_from(details.get("uid")?).ok())
        .collect()
}

/// Prefers the user at the screen, then the superuser, then whoever polkit names first.
fn choose_id(ids: &[u32], own_id: u32) -> Option<u32> {
    const SUPERUSER: u32 = 0;
    let preferred = [own_id, SUPERUSER].into_iter().find(|id| ids.contains(id));
    preferred.or_else(|| ids.first().copied())
}

fn choose_account(ids: &[u32], own_id: u32) -> Option<String> {
    let id = choose_id(ids, own_id)?;
    let user = User::from_uid(Uid::from_raw(id)).ok().flatten()?;
    Some(user.name)
}

fn locale() -> String {
    let set = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(|name| std::env::var(name).ok());
    set.into_iter()
        .find(|value| !value.is_empty())
        .unwrap_or_else(|| FALLBACK_LOCALE.to_owned())
}

pub fn start(wake: Wake) -> io::Result<Receiver<AgentEvent>> {
    let (events, received) = channel();
    thread::Builder::new().name("permissions".to_owned()).spawn(move || {
        if let Err(error) = zbus::block_on(connect(events, wake)) {
            warn!(%error, "Programs cannot ask for the password of an administrator");
        }
    })?;
    Ok(received)
}

async fn connect(events: Sender<AgentEvent>, wake: Wake) -> zbus::Result<()> {
    let bus = Connection::system().await?;
    let session = login::own_session(&bus).await?.id().await?;
    serve(&bus, &session, events, wake).await
}

async fn serve(bus: &Connection, session: &str, events: Sender<AgentEvent>, wake: Wake) -> zbus::Result<()> {
    let service = Service {
        events: events.clone(),
        wake: wake.clone(),
    };
    bus.object_server().at(OBJECT_PATH, service).await?;
    let authority = AuthorityProxy::new(bus).await?;
    let details = HashMap::from([("session-id".to_owned(), Variant::from(session))]);
    let subject = ("unix-session".to_owned(), details);
    let locale = locale();
    let register = || authority.register_authentication_agent(&subject, &locale, OBJECT_PATH);
    register().await?;
    info!("Asking for passwords in this session");
    let mut owners = authority.inner().receive_owner_changed().await?;
    while let Some(owner) = owners.next().await {
        if owner.is_some() {
            register().await?;
            continue;
        }
        if events.send(AgentEvent::Forgotten).is_err() {
            break;
        }
        wake();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_user_at_the_screen_is_asked_first() {
        assert_eq!(choose_id(&[0, 1001, 1000], 1000), Some(1000));
        assert_eq!(choose_id(&[1001, 0], 1000), Some(0));
        assert_eq!(choose_id(&[1002, 1001], 1000), Some(1002));
        assert_eq!(choose_id(&[], 1000), None);
    }

    #[test]
    fn only_people_can_be_asked() {
        let identity = |kind: &str, key: &str, id: u32| {
            let value = OwnedVariant::from(id);
            (kind.to_owned(), HashMap::from([(key.to_owned(), value)]))
        };
        let identities = [identity("unix-group", "gid", 10), identity("unix-user", "uid", 7)];
        assert_eq!(user_ids(&identities), [7]);
    }
}
