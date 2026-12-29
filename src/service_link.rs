//! Follows a service on a message bus and passes on what the user wants from it.

use std::{
    future::Future,
    io,
    num::NonZeroUsize,
    sync::mpsc::{Receiver, Sender, channel},
    thread,
};

use futures::{
    StreamExt,
    channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded},
    stream::select_all,
};
use rmutter::Waker;
use tracing::{debug, warn};
use zbus::{Connection, MatchRule, MessageStream, fdo::DBusProxy, message::Type};

/// Who a service works for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bus {
    /// All users of the computer.
    Computer,
    /// The user who is logged in.
    Session,
}

/// A program that keeps some state and changes it on request.
pub trait Service: 'static {
    const BUS: Bus;
    const BUS_NAME: &'static str;
    /// The object whose signals mean that something changed, or none for every object.
    const WATCHED_PATH: Option<&'static str>;
    /// What is known about the service, where the default means that it is missing.
    type State: Clone + Default + PartialEq + Send;
    type Request: Send + std::fmt::Debug;

    fn read(bus: &Connection) -> impl Future<Output = zbus::Result<Self::State>>;
    fn apply(bus: &Connection, request: &Self::Request) -> impl Future<Output = zbus::Result<()>>;
}

pub struct ServiceLink<S: Service> {
    state: S::State,
    states: Receiver<S::State>,
    requests: UnboundedSender<S::Request>,
}

impl<S: Service> ServiceLink<S> {
    pub fn start(waker: Waker) -> io::Result<Self> {
        let (sender, states) = channel();
        let (requests, received) = unbounded();
        thread::Builder::new()
            .name(S::BUS_NAME.rsplit('.').next().unwrap_or_default().to_owned())
            .spawn(move || {
                let followed = zbus::block_on(async {
                    let bus = match S::BUS {
                        Bus::Computer => Connection::system().await?,
                        Bus::Session => Connection::session().await?,
                    };
                    follow::<S>(&bus, received, &sender, || waker.wake()).await
                });
                if let Err(error) = followed {
                    warn!(%error, service = S::BUS_NAME, "The desktop does not follow a service");
                }
            })?;
        Ok(Self {
            state: S::State::default(),
            states,
            requests,
        })
    }

    pub fn state(&self) -> &S::State {
        &self.state
    }

    /// Takes in the last change.
    pub fn refresh(&mut self) {
        self.has_changed();
    }

    /// Takes in the last change and returns whether there was one.
    pub fn has_changed(&mut self) -> bool {
        let last = self.states.try_iter().last();
        let has_changed = last.is_some();
        if let Some(state) = last {
            self.state = state;
        }
        has_changed
    }

    pub fn request(&self, request: S::Request) {
        if self.requests.unbounded_send(request).is_err() {
            warn!(service = S::BUS_NAME, "The service cannot be reached");
        }
    }
}

enum Event<R> {
    Changed,
    Request(R),
}

/// Reads the state unless the service does not run, since asking would start it.
async fn read_if_running<S: Service>(bus: &Connection, names: &DBusProxy<'_>) -> zbus::Result<S::State> {
    if !names.name_has_owner(S::BUS_NAME.try_into()?).await? {
        return Ok(S::State::default());
    }
    Ok(S::read(bus).await.unwrap_or_else(|error| {
        debug!(%error, service = S::BUS_NAME, "The service gave no answer");
        S::State::default()
    }))
}

async fn follow<S: Service>(
    bus: &Connection,
    requests: UnboundedReceiver<S::Request>,
    states: &Sender<S::State>,
    wake: impl Fn(),
) -> zbus::Result<()> {
    const MAX_WAITING_SIGNALS: NonZeroUsize = NonZeroUsize::new(64).unwrap();
    let mut rule = MatchRule::builder().msg_type(Type::Signal).sender(S::BUS_NAME);
    if let Some(path) = S::WATCHED_PATH {
        rule = rule.path(path);
    }
    let signals = MessageStream::for_match_rule(rule.build()?, bus, Some(MAX_WAITING_SIGNALS)).await?;
    let names = DBusProxy::new(bus).await?;
    let owners = names.receive_name_owner_changed_with_args(&[(0, S::BUS_NAME)]).await?;
    let mut events = select_all([
        signals.map(|_| Event::Changed).boxed(),
        owners.map(|_| Event::Changed).boxed(),
        requests.map(Event::Request).boxed(),
    ]);
    let mut last = S::State::default();
    loop {
        let state = read_if_running::<S>(bus, &names).await?;
        if state != last {
            last = state.clone();
            if states.send(state).is_err() {
                return Ok(());
            }
            wake();
        }
        match events.next().await {
            Some(Event::Changed) => {}
            Some(Event::Request(request)) => {
                if let Err(error) = S::apply(bus, &request).await {
                    warn!(%error, ?request, service = S::BUS_NAME, "The service refused a change");
                }
            }
            None => return Ok(()),
        }
    }
}
