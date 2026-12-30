//! Follows the login manager, which says when to lock and when the computer goes to sleep.

use std::{
    io,
    sync::mpsc::{Receiver, Sender, channel},
    thread,
    time::Duration,
};

use futures::{StreamExt, future::ready, stream::select_all};
use rmutter::Waker;
use tracing::{error, info, warn};
use zbus::{Connection, OwnedFd, OwnedObjectPath};

/// How long sleep waits for the locked screen to appear.
const LOCK_TIME: Duration = Duration::from_secs(2);
const POWER_BUTTON: &str = "handle-power-key";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoginEvent {
    Lock,
    Unlock,
}

#[derive(Clone, Copy, Debug)]
enum Signal {
    Lock,
    Unlock,
    Sleep { is_starting: bool },
}

#[zbus::proxy(
    interface = "org.freedesktop.login1.Manager",
    default_service = "org.freedesktop.login1",
    default_path = "/org/freedesktop/login1"
)]
trait LoginManager {
    fn get_session(&self, id: &str) -> zbus::Result<OwnedObjectPath>;
    fn inhibit(&self, what: &str, who: &str, why: &str, mode: &str) -> zbus::Result<OwnedFd>;

    #[zbus(signal)]
    fn prepare_for_sleep(&self, is_starting: bool) -> zbus::Result<()>;
}

#[zbus::proxy(
    interface = "org.freedesktop.login1.Session",
    default_service = "org.freedesktop.login1"
)]
pub trait LoginSession {
    #[zbus(property(emits_changed_signal = "const"))]
    fn id(&self) -> zbus::Result<String>;
    fn set_locked_hint(&self, is_locked: bool) -> zbus::Result<()>;

    #[zbus(signal)]
    fn lock(&self) -> zbus::Result<()>;

    #[zbus(signal)]
    fn unlock(&self) -> zbus::Result<()>;
}

pub struct LoginWatch {
    events: Receiver<LoginEvent>,
    lock_changes: Sender<bool>,
    hints: Sender<bool>,
}

impl LoginWatch {
    pub fn start(waker: Waker) -> io::Result<Self> {
        let (sender, events) = channel();
        let (lock_changes, shown) = channel();
        let (hints, wanted_hints) = channel();
        thread::Builder::new().name("login".to_owned()).spawn(move || {
            if let Err(error) = zbus::block_on(follow_computer(&sender, &shown, &waker)) {
                error!(%error, "The screen will not lock before the computer sleeps");
            }
        })?;
        thread::Builder::new()
            .name("lock hint".to_owned())
            .spawn(move || report_hints(&wanted_hints))?;
        Ok(Self {
            events,
            lock_changes,
            hints,
        })
    }

    pub fn event(&self) -> Option<LoginEvent> {
        self.events.try_recv().ok()
    }

    /// Says that the screen now shows the lock screen, or no longer does.
    pub fn lock_changed(&self, is_locked: bool) {
        let is_followed = self.lock_changes.send(is_locked).is_ok();
        let is_reported = self.hints.send(is_locked).is_ok();
        if !is_followed || !is_reported {
            warn!(
                is_locked,
                "The login manager does not know whether the screen is locked"
            );
        }
    }
}

pub async fn own_session(bus: &Connection) -> zbus::Result<LoginSessionProxy<'static>> {
    const OF_THIS_PROGRAM: &str = "auto";
    let path = LoginManagerProxy::new(bus).await?.get_session(OF_THIS_PROGRAM).await?;
    LoginSessionProxy::builder(bus).path(path).build().await
}

fn report_hints(wanted: &Receiver<bool>) {
    while let Ok(is_locked) = wanted.recv() {
        let reported = zbus::block_on(async {
            let bus = Connection::system().await?;
            own_session(&bus).await?.set_locked_hint(is_locked).await
        });
        if let Err(error) = reported {
            warn!(%error, "Could not tell the login manager about the lock");
        }
    }
}

/// Makes sleep wait until the returned handle is dropped.
async fn delay_sleep(manager: &LoginManagerProxy<'_>) -> Option<OwnedFd> {
    let delay = manager
        .inhibit("sleep", "RUNOME", "The screen locks first", "delay")
        .await;
    delay
        .inspect_err(|error| warn!(%error, "The computer may sleep before the screen is locked"))
        .ok()
}

/// Keeps the login manager from switching the computer off at a press of the power button.
async fn take_power_button(manager: &LoginManagerProxy<'_>) -> Option<OwnedFd> {
    let taken = manager
        .inhibit(
            POWER_BUTTON,
            "RUNOME",
            "The desktop decides what the button does",
            "block",
        )
        .await;
    taken
        .inspect_err(|error| warn!(%error, "The power button switches the computer off at once"))
        .ok()
}

async fn follow_computer(events: &Sender<LoginEvent>, shown: &Receiver<bool>, waker: &Waker) -> zbus::Result<()> {
    let bus = Connection::system().await?;
    follow(&bus, events, shown, || waker.wake()).await
}

/// Passes on events until nobody listens anymore.
async fn follow(
    bus: &Connection,
    events: &Sender<LoginEvent>,
    shown: &Receiver<bool>,
    wake: impl Fn(),
) -> zbus::Result<()> {
    let manager = LoginManagerProxy::new(bus).await?;
    let session = own_session(bus).await?;
    let sleeps = manager.receive_prepare_for_sleep().await?.filter_map(|signal| {
        let is_starting = signal.args().ok().map(|args| *args.is_starting());
        ready(is_starting.map(|is_starting| Signal::Sleep { is_starting }))
    });
    let locks = session.receive_lock().await?.map(|_| Signal::Lock);
    let unlocks = session.receive_unlock().await?.map(|_| Signal::Unlock);
    let mut signals = select_all([sleeps.boxed(), locks.boxed(), unlocks.boxed()]);
    let mut delay = delay_sleep(&manager).await;
    let _power_button = take_power_button(&manager).await;
    info!("Following the login manager");
    while let Some(signal) = signals.next().await {
        let event = match signal {
            Signal::Lock => LoginEvent::Lock,
            Signal::Unlock => LoginEvent::Unlock,
            Signal::Sleep { is_starting: false } => {
                delay = delay_sleep(&manager).await;
                continue;
            }
            Signal::Sleep { is_starting: true } => LoginEvent::Lock,
        };
        // Older reports would end the wait before the screen is locked.
        while shown.try_recv().is_ok() {}
        if events.send(event).is_err() {
            return Ok(());
        }
        wake();
        if matches!(signal, Signal::Sleep { .. }) {
            if shown.recv_timeout(LOCK_TIME).is_err() {
                warn!("The computer sleeps before the screen is locked");
            }
            delay = None;
        }
    }
    drop(delay);
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;

    use zbus::{ObjectPath, connection::Builder};

    use super::*;

    const MANAGER: &str = "/org/freedesktop/login1";
    const SESSION: &str = "/org/freedesktop/login1/session/test";
    const WAIT: Duration = Duration::from_secs(5);

    /// Stands in for the login manager and keeps the other end of each sleep delay.
    struct FakeManager {
        delays: Sender<UnixStream>,
    }

    #[zbus::interface(name = "org.freedesktop.login1.Manager")]
    impl FakeManager {
        fn get_session(&self, _id: &str) -> ObjectPath<'static> {
            ObjectPath::from_static_str_unchecked(SESSION)
        }

        fn inhibit(&self, what: &str, _who: &str, _why: &str, _mode: &str) -> OwnedFd {
            let (ours, theirs) = UnixStream::pair().expect("sockets are available");
            ours.set_read_timeout(Some(WAIT)).expect("the time is valid");
            if what != POWER_BUTTON {
                self.delays.send(ours).expect("the test still runs");
            }
            std::os::fd::OwnedFd::from(theirs).into()
        }
    }

    async fn connect(manager: FakeManager) -> (Connection, Connection) {
        let (ours, theirs) = UnixStream::pair().expect("sockets are available");
        let server = Builder::unix_stream(ours)
            .server(zbus::Guid::generate())
            .p2p()
            .serve_at(MANAGER, manager);
        let client = Builder::unix_stream(theirs).p2p();
        let (server, client) = futures::join!(server.build(), client.build());
        (
            server.expect("the fake manager starts"),
            client.expect("the fake manager answers"),
        )
    }

    /// Returns whether the other side let go of a delay.
    fn is_released(mut delay: &UnixStream) -> bool {
        use std::io::Read;
        delay.read(&mut [0]).is_ok_and(|count| count == 0)
    }

    #[test]
    fn sleep_waits_until_the_screen_is_locked() {
        let (delay_sender, delays) = channel();
        let (server, client) = zbus::block_on(connect(FakeManager { delays: delay_sender }));
        let (sender, events) = channel();
        let (lock_changes, shown) = channel();
        thread::spawn(move || zbus::block_on(follow(&client, &sender, &shown, || {})));
        let sleep = |is_starting: bool| {
            let sent = server.emit_signal(
                None::<&str>,
                MANAGER,
                "org.freedesktop.login1.Manager",
                "PrepareForSleep",
                &is_starting,
            );
            zbus::block_on(sent).expect("the signal is sent");
        };

        let first = delays.recv_timeout(WAIT).expect("sleep is delayed");
        sleep(true);
        assert_eq!(events.recv_timeout(WAIT), Ok(LoginEvent::Lock));
        first.set_nonblocking(true).expect("the socket is ours");
        assert!(!is_released(&first), "the computer slept with an open screen");
        first.set_nonblocking(false).expect("the socket is ours");
        lock_changes.send(true).expect("the watch still runs");
        assert!(is_released(&first), "the computer never slept");

        sleep(false);
        assert!(delays.recv_timeout(WAIT).is_ok(), "the next sleep is not delayed");
    }
}
