//! Follows a service of the computer and passes on what the user wants from it.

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

/// One service on the system bus.
pub trait SystemService: 'static {
    const BUS_NAME: &'static str;
    /// The object whose signals mean that something changed, or none for every object.
    const WATCHED_PATH: Option<&'static str>;
    /// What is known about the service, where the default means that it is missing.
    type State: Clone + Default + PartialEq + Send;
    type Request: Send + std::fmt::Debug;

    fn read(bus: &Connection) -> impl Future<Output = zbus::Result<Self::State>>;
    fn apply(bus: &Connection, request: &Self::Request) -> impl Future<Output = zbus::Result<()>>;
}

pub struct SystemLink<S: SystemService> {
    state: S::State,
    states: Receiver<S::State>,
    requests: UnboundedSender<S::Request>,
}

impl<S: SystemService> SystemLink<S> {
    pub fn start(waker: Waker) -> io::Result<Self> {
        let (sender, states) = channel();
        let (requests, received) = unbounded();
        thread::Builder::new()
            .name(S::BUS_NAME.rsplit('.').next().unwrap_or_default().to_owned())
            .spawn(move || {
                let followed = zbus::block_on(async {
                    let bus = Connection::system().await?;
                    follow::<S>(&bus, received, &sender, || waker.wake()).await
                });
                if let Err(error) = followed {
                    warn!(%error, service = S::BUS_NAME, "The system menu does not follow a service");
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

    pub fn refresh(&mut self) {
        if let Some(state) = self.states.try_iter().last() {
            self.state = state;
        }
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
async fn read_if_running<S: SystemService>(bus: &Connection, names: &DBusProxy<'_>) -> zbus::Result<S::State> {
    if !names.name_has_owner(S::BUS_NAME.try_into()?).await? {
        return Ok(S::State::default());
    }
    Ok(S::read(bus).await.unwrap_or_else(|error| {
        debug!(%error, service = S::BUS_NAME, "The service gave no answer");
        S::State::default()
    }))
}

async fn follow<S: SystemService>(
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
