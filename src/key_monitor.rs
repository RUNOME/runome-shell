//! Lets a screen reader hear keys and keep some of them for its commands.

use std::{
    collections::HashSet,
    io,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};

use futures::{
    FutureExt, StreamExt,
    channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded},
};
use rmutter::KeyReport;
use tracing::warn;
use zbus::{
    connection,
    fdo::{self, DBusProxy, RequestNameFlags},
    message::Header,
    names::{BusName, UniqueName},
    object_server::SignalEmitter,
};

const BUS_NAME: &str = "org.freedesktop.a11y.Manager";
const OBJECT_PATH: &str = "/org/freedesktop/a11y/Manager";
/// Only the program with this name may hear keys, which other programs must not.
const READER_NAME: &str = "org.gnome.Orca.KeyboardMonitor";
/// A key of the screen reader that is pressed twice this quickly does what it usually does.
const DOUBLE_PRESS_TIME: Duration = Duration::from_millis(400);
/// Caps Lock and Num Lock, which do not count when keys are compared.
const LOCKS: u32 = 1 << 1 | 1 << 4;
/// More keys than any screen reader has commands.
const MAX_GRABS: usize = 4096;

/// What the screen reader wants to hear.
#[derive(Debug, Default)]
struct Wishes {
    takes_all: bool,
    watches: bool,
    /// Keys that make every key pressed with them a command.
    command_keys: Vec<u32>,
    /// Keys with the modifiers they are pressed with.
    grabs: HashSet<(u32, u32)>,
    /// Numbers of the keys that programs did not see pressed.
    held: HashSet<u32>,
    held_command_keys: HashSet<u32>,
    last_command_key: Option<(u32, Instant)>,
}

/// What happens to a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Decision {
    is_heard: bool,
    is_taken: bool,
}

impl Wishes {
    /// Decides about a key, where nobody may hear the letters of a password.
    fn decide(&mut self, key: KeyReport, is_private: bool, now: Instant) -> Decision {
        let is_taken = if key.is_pressed {
            self.takes(key, is_private, now)
        } else {
            self.held_command_keys.remove(&key.code);
            self.held.remove(&key.code)
        };
        if key.is_pressed && is_taken {
            self.held.insert(key.code);
        }
        Decision {
            is_heard: is_taken || self.watches && !is_private,
            is_taken,
        }
    }

    fn takes(&mut self, key: KeyReport, is_private: bool, now: Instant) -> bool {
        let symbol = key.key.raw();
        if self.command_keys.contains(&symbol) {
            let last = self.last_command_key.replace((symbol, now));
            let is_double =
                last.is_some_and(|(other, at)| other == symbol && now.duration_since(at) < DOUBLE_PRESS_TIME);
            if is_double {
                self.last_command_key = None;
                return false;
            }
            self.held_command_keys.insert(key.code);
            return true;
        }
        let is_command = !self.held_command_keys.is_empty();
        is_command || self.grabs.contains(&(symbol, key.modifiers & !LOCKS)) || self.takes_all && !is_private
    }
}

type Shared = Arc<Mutex<Wishes>>;

fn open(wishes: &Shared) -> MutexGuard<'_, Wishes> {
    wishes.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The connection to the screen reader.
pub struct KeyMonitor {
    wishes: Shared,
    reports: UnboundedSender<KeyReport>,
}

impl KeyMonitor {
    pub fn start() -> io::Result<Self> {
        let wishes = Shared::default();
        let (reports, received) = unbounded();
        let service = Service { wishes: wishes.clone() };
        thread::Builder::new().name("key monitor".to_owned()).spawn(move || {
            if let Err(error) = zbus::block_on(connect_and_serve(service, received)) {
                warn!(%error, "Screen readers do not hear keys");
            }
        })?;
        Ok(Self { wishes, reports })
    }

    /// Tells the screen reader about a key and returns whether nobody else gets it.
    pub fn key(&self, key: KeyReport, is_private: bool) -> bool {
        let decision = open(&self.wishes).decide(key, is_private, Instant::now());
        if decision.is_heard && self.reports.unbounded_send(key).is_err() {
            // Without the connection the keys belong to the programs again.
            *open(&self.wishes) = Wishes::default();
            return false;
        }
        decision.is_taken
    }
}

struct Service {
    wishes: Shared,
}

impl Service {
    /// Refuses every program but the screen reader.
    async fn check(&self, header: &Header<'_>, bus: &zbus::Connection) -> fdo::Result<()> {
        let owner = reader(bus).await?;
        if owner.is_some() && owner.as_ref().map(|owner| owner.as_str()) == header.sender().map(|name| name.as_str()) {
            return Ok(());
        }
        Err(fdo::Error::AccessDenied(
            "Only the screen reader may hear keys".to_owned(),
        ))
    }
}

/// Returns the connection of the screen reader.
async fn reader(bus: &zbus::Connection) -> fdo::Result<Option<UniqueName<'static>>> {
    let owner = DBusProxy::new(bus)
        .await?
        .get_name_owner(BusName::try_from(READER_NAME)?)
        .await;
    match owner {
        Ok(owner) => Ok(Some(owner.into())),
        Err(fdo::Error::NameHasNoOwner(_)) => Ok(None),
        Err(error) => Err(error),
    }
}

#[zbus::interface(name = "org.freedesktop.a11y.KeyboardMonitor")]
impl Service {
    async fn grab_keyboard(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] bus: &zbus::Connection,
    ) -> fdo::Result<()> {
        self.check(&header, bus).await?;
        open(&self.wishes).takes_all = true;
        Ok(())
    }

    async fn ungrab_keyboard(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] bus: &zbus::Connection,
    ) -> fdo::Result<()> {
        self.check(&header, bus).await?;
        open(&self.wishes).takes_all = false;
        Ok(())
    }

    async fn watch_keyboard(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] bus: &zbus::Connection,
    ) -> fdo::Result<()> {
        self.check(&header, bus).await?;
        open(&self.wishes).watches = true;
        Ok(())
    }

    async fn unwatch_keyboard(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] bus: &zbus::Connection,
    ) -> fdo::Result<()> {
        self.check(&header, bus).await?;
        open(&self.wishes).watches = false;
        Ok(())
    }

    async fn set_key_grabs(
        &self,
        modifiers: Vec<u32>,
        keystrokes: Vec<(u32, u32)>,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] bus: &zbus::Connection,
    ) -> fdo::Result<()> {
        self.check(&header, bus).await?;
        if modifiers.len() + keystrokes.len() > MAX_GRABS {
            return Err(fdo::Error::LimitsExceeded("Too many keys".to_owned()));
        }
        let mut wishes = open(&self.wishes);
        wishes.command_keys = modifiers;
        wishes.grabs = keystrokes.into_iter().collect();
        Ok(())
    }

    #[zbus(signal)]
    async fn key_event(
        emitter: &SignalEmitter<'_>,
        released: bool,
        state: u32,
        keysym: u32,
        unichar: u32,
        keycode: u16,
    ) -> zbus::Result<()>;
}

/// Takes the name of the service unless another desktop already has it.
async fn connect_and_serve(service: Service, reports: UnboundedReceiver<KeyReport>) -> zbus::Result<()> {
    let wishes = service.wishes.clone();
    let bus = connection::Builder::session()
        .serve_at(OBJECT_PATH, service)
        .build()
        .await?;
    bus.request_name_with_flags(BUS_NAME, RequestNameFlags::DO_NOT_QUEUE)
        .await?;
    serve(&bus, &wishes, reports).await
}

/// Passes keys on to the screen reader, and forgets its wishes when it ends.
async fn serve(bus: &zbus::Connection, wishes: &Shared, mut reports: UnboundedReceiver<KeyReport>) -> zbus::Result<()> {
    let names = DBusProxy::new(bus).await?;
    let mut changes = names.receive_name_owner_changed_with_args(&[(0, READER_NAME)]).await?;
    let mut listener = reader(bus).await?;
    loop {
        futures::select_biased! {
            change = changes.next().fuse() => {
                let Some(change) = change else {
                    return Ok(());
                };
                *open(wishes) = Wishes::default();
                listener = change.args()?.new_owner().as_ref().map(|name| name.to_owned());
            }
            report = reports.next() => {
                let Some(report) = report else {
                    return Ok(());
                };
                if let Some(listener) = &listener {
                    send(bus, listener, report).await?;
                }
            }
        }
    }
}

async fn send(bus: &zbus::Connection, listener: &UniqueName<'_>, key: KeyReport) -> zbus::Result<()> {
    let emitter = SignalEmitter::new(bus, OBJECT_PATH)?.set_destination(listener.to_owned().into());
    let letter = key.key.key_char().map_or(0, u32::from);
    let code = u16::try_from(key.code).unwrap_or_default();
    Service::key_event(&emitter, !key.is_pressed, key.modifiers, key.key.raw(), letter, code).await
}

#[cfg(test)]
mod tests {
    use rmutter::Keysym;

    use super::*;

    const CTRL: u32 = 1 << 2;

    fn key(key: Keysym, is_pressed: bool, modifiers: u32) -> KeyReport {
        KeyReport {
            key,
            code: key.raw(),
            is_pressed,
            modifiers,
        }
    }

    fn reader() -> Wishes {
        Wishes {
            watches: true,
            command_keys: vec![Keysym::Insert.raw()],
            grabs: HashSet::from([(Keysym::F5.raw(), CTRL)]),
            ..Wishes::default()
        }
    }

    const HEARD: Decision = Decision {
        is_heard: true,
        is_taken: false,
    };
    const TAKEN: Decision = Decision {
        is_heard: true,
        is_taken: true,
    };
    const PRIVATE: Decision = Decision {
        is_heard: false,
        is_taken: false,
    };

    #[test]
    fn keys_pressed_with_the_key_of_the_reader_are_commands() {
        let (mut wishes, now) = (reader(), Instant::now());
        let mut press = |symbol, is_pressed| wishes.decide(key(symbol, is_pressed, 0), false, now);
        assert_eq!(press(Keysym::h, true), HEARD);
        assert_eq!(press(Keysym::h, false), HEARD);
        assert_eq!(press(Keysym::Insert, true), TAKEN);
        assert_eq!(press(Keysym::h, true), TAKEN);
        assert_eq!(press(Keysym::Insert, false), TAKEN);
        // Programs that did not see a key pressed must not see it released.
        assert_eq!(press(Keysym::h, false), TAKEN);
        assert_eq!(press(Keysym::h, true), HEARD);
    }

    #[test]
    fn the_key_of_the_reader_works_as_usual_when_pressed_twice() {
        let (mut wishes, now) = (reader(), Instant::now());
        let mut press = |is_pressed, at| wishes.decide(key(Keysym::Insert, is_pressed, 0), false, at);
        assert_eq!(press(true, now), TAKEN);
        assert_eq!(press(false, now), TAKEN);
        assert_eq!(press(true, now), HEARD);
        assert_eq!(press(false, now), HEARD);
        assert_eq!(press(true, now + DOUBLE_PRESS_TIME), TAKEN);
    }

    #[test]
    fn single_keys_need_their_modifiers_but_not_num_lock() {
        let (mut wishes, now) = (reader(), Instant::now());
        assert_eq!(wishes.decide(key(Keysym::F5, true, 0), false, now), HEARD);
        assert_eq!(wishes.decide(key(Keysym::F5, true, CTRL | LOCKS), false, now), TAKEN);
    }

    #[test]
    fn nobody_hears_a_password_but_commands_still_work() {
        let (mut wishes, now) = (reader(), Instant::now());
        wishes.takes_all = true;
        assert_eq!(wishes.decide(key(Keysym::p, true, 0), true, now), PRIVATE);
        assert_eq!(wishes.decide(key(Keysym::F5, true, CTRL), true, now), TAKEN);
        assert_eq!(wishes.decide(key(Keysym::p, true, 0), false, now), TAKEN);
    }
}
