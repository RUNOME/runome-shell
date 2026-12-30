//! Lets other programs ask to see the screen through the desktop portal.

use std::{
    collections::HashMap,
    io,
    sync::{Arc, Mutex, PoisonError, mpsc::Sender},
    thread,
};

use futures::{
    StreamExt,
    channel::{mpsc, oneshot},
    future::{Either, select},
};
use serde::{Deserialize, Serialize};
use tracing::{info, warn};
use zbus::{
    Connection, ObjectServer, OwnedObjectPath, OwnedVariant, Type, Variant, as_variant::optional, connection,
    object_server::SignalEmitter,
};

use super::{
    access::{AccessPortal, AccessRequest},
    background::{AppStates, BackgroundPortal, BackgroundRequest},
    picture_portal::PicturePortal,
};
use crate::{permission::Wake, screenshot::PictureRequest};

const NAME: &str = "org.freedesktop.impl.portal.desktop.runome-shell";
const PATH: &str = "/org/freedesktop/portal/desktop";
/// The version of the interface that this follows.
const VERSION: u32 = 5;
const SESSION_VERSION: u32 = 1;

/// How a request ended, in the numbers of the portal.
pub(super) const CHOSEN: u32 = 0;
pub(super) const CANCELLED: u32 = 1;
const FAILED: u32 = 2;

/// The kinds of things to share, in the bits of the portal.
const SCREENS: u32 = 1;
const WINDOWS: u32 = 2;

/// Whether the pointer is in the pictures, in the bits of the portal.
const POINTER_HIDDEN: u32 = 1;
const POINTER_DRAWN: u32 = 2;

/// The program has to ask again next time.
const NOT_REMEMBERED: u32 = 0;
/// Names this desktop and the form of its data in what the portal keeps for a program.
const MEMORY_OWNER: &str = "RUNOME";
const MEMORY_VERSION: u32 = 1;

/// What a program wants to see.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wish {
    pub takes_screens: bool,
    pub takes_windows: bool,
    pub takes_many: bool,
    pub shows_pointer: bool,
    /// Whether the program can keep the choice for the next time, in the numbers of the portal.
    memory_mode: u32,
    /// What the user let it see the last time.
    pub before: Vec<Remembered>,
}

impl Wish {
    pub fn can_be_remembered(&self) -> bool {
        self.memory_mode != NOT_REMEMBERED
    }
}

/// Something the user shared before, in a form that lasts longer than the session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Remembered {
    Screen(String),
    Window { app_id: String, title: String },
}

/// The kind in the bits of the portal, the name of the screen or program and the title of the window.
type MemoryParts = (u32, String, String);

/// The owner, the version and the data, as the portal keeps them.
type Memory = (String, u32, OwnedVariant);

fn memory_of(shared: Vec<Remembered>) -> zbus::Result<Memory> {
    let parts: Vec<MemoryParts> = shared
        .into_iter()
        .map(|item| match item {
            Remembered::Screen(name) => (SCREENS, name, String::new()),
            Remembered::Window { app_id, title } => (WINDOWS, app_id, title),
        })
        .collect();
    let data = OwnedVariant::try_from(Variant::from(parts))?;
    Ok((MEMORY_OWNER.to_owned(), MEMORY_VERSION, data))
}

/// Reads what was shared before, which is nothing when another desktop wrote it.
fn remembered(memory: Option<Memory>) -> Vec<Remembered> {
    let Some((owner, version, data)) = memory else {
        return Vec::new();
    };
    if owner != MEMORY_OWNER || version != MEMORY_VERSION {
        return Vec::new();
    }
    let parts = Vec::<MemoryParts>::try_from(data).unwrap_or_else(|error| {
        warn!(%error, "What was shared before is not known");
        Vec::new()
    });
    parts
        .into_iter()
        .map(|(kind, name, title)| match kind {
            WINDOWS => Remembered::Window { app_id: name, title },
            _ => Remembered::Screen(name),
        })
        .collect()
}

/// What the user decided about a program that wants to see something.
#[derive(Debug)]
pub struct ShareAnswer {
    pub streams: Vec<ChosenStream>,
    /// What the program may see again without a question.
    pub remembered: Vec<Remembered>,
}

/// A program that waits until the user chose what to share.
#[derive(Debug)]
pub struct ShareRequest {
    pub session: String,
    pub app_id: String,
    pub wish: Wish,
    pub answer: oneshot::Sender<ShareAnswer>,
}

/// Something the user shares with the program.
#[derive(Debug)]
pub struct ChosenStream {
    pub node: oneshot::Receiver<u32>,
    pub is_window: bool,
    /// Where a screen is on the desktop.
    pub position: Option<(i32, i32)>,
    pub size: (i32, i32),
}

#[derive(Debug)]
pub enum SharingEvent {
    Asked(ShareRequest),
    /// A program wants a picture or a color of the screen.
    PictureAsked(PictureRequest),
    AccessAsked(AccessRequest),
    BackgroundAsked(BackgroundRequest),
    /// The program looks no longer.
    SessionClosed(String),
    /// The stream with this number ended.
    StreamEnded(u64),
}

/// A session that ends.
struct Ending {
    session: OwnedObjectPath,
    /// Whether the program has to hear of it.
    is_news: bool,
}

/// What the desktop wants the portal to do.
enum Errand {
    End(Ending),
    AppsChanged,
}

/// Sends news of the desktop to programs.
#[derive(Clone)]
pub struct PortalLink(mpsc::UnboundedSender<Errand>);

impl PortalLink {
    /// Tells a program that it cannot see the screen any longer.
    pub fn close(&self, session: &str) {
        match OwnedObjectPath::try_from(session) {
            Ok(session) => self.send(Errand::End(Ending { session, is_news: true })),
            Err(error) => warn!(%error, "A program chose a name for its session that is not valid"),
        }
    }

    /// Tells the portal to ask again which programs have windows.
    pub fn apps_changed(&self) {
        self.send(Errand::AppsChanged);
    }

    fn send(&self, errand: Errand) {
        if self.0.unbounded_send(errand).is_err() {
            info!("The portal ended before the desktop");
        }
    }
}

#[derive(Clone)]
pub(super) struct Reporter {
    events: Sender<SharingEvent>,
    pub wake: Wake,
}

impl Reporter {
    pub fn report(&self, event: SharingEvent) {
        if self.events.send(event).is_ok() {
            (self.wake)();
        }
    }
}

#[derive(Debug, Default, Deserialize, Type)]
#[serde(default)]
#[zbus(signature = "a{sv}")]
struct SourceOptions {
    #[serde(with = "optional")]
    types: Option<u32>,
    #[serde(with = "optional")]
    multiple: Option<bool>,
    #[serde(with = "optional")]
    cursor_mode: Option<u32>,
    #[serde(with = "optional")]
    persist_mode: Option<u32>,
    #[serde(with = "optional")]
    restore_data: Option<Memory>,
}

impl SourceOptions {
    fn wish(self) -> Wish {
        let types = self.types.unwrap_or(SCREENS);
        Wish {
            takes_screens: types & SCREENS != 0,
            takes_windows: types & WINDOWS != 0,
            takes_many: self.multiple.unwrap_or(false),
            shows_pointer: self.cursor_mode == Some(POINTER_DRAWN),
            memory_mode: self.persist_mode.unwrap_or(NOT_REMEMBERED),
            before: remembered(self.restore_data),
        }
    }
}

/// Options that this desktop has no use for.
#[derive(Debug, Default, Deserialize, Type)]
#[serde(default)]
#[zbus(signature = "a{sv}")]
struct NoOptions {}

#[derive(Debug, Serialize, Type)]
#[zbus(signature = "a{sv}")]
struct StreamDetails {
    #[serde(with = "optional", skip_serializing_if = "Option::is_none")]
    position: Option<(i32, i32)>,
    #[serde(with = "optional")]
    size: Option<(i32, i32)>,
    #[serde(with = "optional")]
    source_type: Option<u32>,
}

#[derive(Debug, Default, Serialize, Type)]
#[zbus(signature = "a{sv}")]
struct Results {
    #[serde(with = "optional", skip_serializing_if = "Option::is_none")]
    streams: Option<Vec<(u32, StreamDetails)>>,
    #[serde(with = "optional", skip_serializing_if = "Option::is_none")]
    persist_mode: Option<u32>,
    #[serde(with = "optional", skip_serializing_if = "Option::is_none")]
    restore_data: Option<Memory>,
}

/// Stands for one question, which the program can take back.
struct RequestObject(Mutex<Option<oneshot::Sender<()>>>);

#[zbus::interface(name = "org.freedesktop.impl.portal.Request")]
impl RequestObject {
    fn close(&self) {
        // Without its sender the question ends.
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

/// Waits for an answer, and returns nothing when the user or the program closed the question.
pub(super) async fn answered<T>(
    server: &ObjectServer,
    handle: &OwnedObjectPath,
    wake: &Wake,
    answer: oneshot::Receiver<T>,
) -> zbus::fdo::Result<Option<T>> {
    let (open, closed) = oneshot::channel();
    server.at(handle, RequestObject(Mutex::new(Some(open)))).await?;
    let answer = match select(answer, closed).await {
        Either::Left((answer, _)) => answer.ok(),
        Either::Right(_) => None,
    };
    // The desktop sees that nobody waits anymore.
    wake();
    server.remove::<RequestObject, _>(handle).await?;
    Ok(answer)
}

/// Stands for everything one program sees.
struct SessionObject {
    path: OwnedObjectPath,
    reporter: Reporter,
    closer: PortalLink,
}

#[zbus::interface(name = "org.freedesktop.impl.portal.Session")]
impl SessionObject {
    fn close(&self) {
        self.reporter.report(SharingEvent::SessionClosed(self.path.to_string()));
        self.closer.send(Errand::End(Ending {
            session: self.path.clone(),
            is_news: false,
        }));
    }

    #[zbus(signal)]
    async fn closed(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(property(emits_changed_signal = "const"), name = "version")]
    fn version(&self) -> u32 {
        SESSION_VERSION
    }
}

struct ScreenCast {
    reporter: Reporter,
    closer: PortalLink,
    /// What the program of each session wants to see.
    wishes: Mutex<HashMap<OwnedObjectPath, Wish>>,
}

impl ScreenCast {
    fn remember(&self, session: OwnedObjectPath, wish: Wish) {
        let mut wishes = self.wishes.lock().unwrap_or_else(PoisonError::into_inner);
        wishes.insert(session, wish);
    }

    /// Returns what a program asked for, which counts once.
    fn take_wish(&self, session: &OwnedObjectPath) -> Option<Wish> {
        let mut wishes = self.wishes.lock().unwrap_or_else(PoisonError::into_inner);
        wishes.remove(session)
    }
}

/// Waits until every stream has its number, or returns nothing when one of them failed.
async fn described(chosen: Vec<ChosenStream>) -> Option<Vec<(u32, StreamDetails)>> {
    let mut streams = Vec::with_capacity(chosen.len());
    for stream in chosen {
        let details = StreamDetails {
            position: stream.position,
            size: Some(stream.size),
            source_type: Some(if stream.is_window { WINDOWS } else { SCREENS }),
        };
        streams.push((stream.node.await.ok()?, details));
    }
    Some(streams)
}

#[zbus::interface(name = "org.freedesktop.impl.portal.ScreenCast")]
impl ScreenCast {
    async fn create_session(
        &self,
        _handle: OwnedObjectPath,
        session_handle: OwnedObjectPath,
        _app_id: &str,
        _options: NoOptions,
        #[zbus(object_server)] server: &ObjectServer,
    ) -> zbus::fdo::Result<(u32, Results)> {
        let session = SessionObject {
            path: session_handle.clone(),
            reporter: self.reporter.clone(),
            closer: self.closer.clone(),
        };
        let old = server.at(&session_handle, session).await?;
        Ok((if old.is_none() { CHOSEN } else { FAILED }, Results::default()))
    }

    fn select_sources(
        &self,
        _handle: OwnedObjectPath,
        session_handle: OwnedObjectPath,
        _app_id: &str,
        options: SourceOptions,
    ) -> (u32, Results) {
        let wish = options.wish();
        if !wish.takes_screens && !wish.takes_windows {
            return (FAILED, Results::default());
        }
        self.remember(session_handle, wish);
        (CHOSEN, Results::default())
    }

    async fn start(
        &self,
        handle: OwnedObjectPath,
        session_handle: OwnedObjectPath,
        app_id: &str,
        _parent_window: &str,
        _options: NoOptions,
        #[zbus(object_server)] server: &ObjectServer,
    ) -> zbus::fdo::Result<(u32, Results)> {
        let Some(wish) = self.take_wish(&session_handle) else {
            return Ok((FAILED, Results::default()));
        };
        let memory_mode = wish.memory_mode;
        let (answer, chosen) = oneshot::channel();
        self.reporter.report(SharingEvent::Asked(ShareRequest {
            session: session_handle.to_string(),
            app_id: app_id.to_owned(),
            wish,
            answer,
        }));
        let Some(chosen) = answered(server, &handle, &self.reporter.wake, chosen).await? else {
            return Ok((CANCELLED, Results::default()));
        };
        let memory = if chosen.remembered.is_empty() {
            None
        } else {
            memory_of(chosen.remembered)
                .inspect_err(|error| warn!(%error, "The choice is not remembered"))
                .ok()
        };
        Ok(match described(chosen.streams).await {
            Some(streams) => {
                let results = Results {
                    streams: Some(streams),
                    persist_mode: Some(if memory.is_some() { memory_mode } else { NOT_REMEMBERED }),
                    restore_data: memory,
                };
                (CHOSEN, results)
            }
            None => (FAILED, Results::default()),
        })
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn available_source_types(&self) -> u32 {
        SCREENS | WINDOWS
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn available_cursor_modes(&self) -> u32 {
        POINTER_HIDDEN | POINTER_DRAWN
    }

    #[zbus(property(emits_changed_signal = "const"), name = "version")]
    fn version(&self) -> u32 {
        VERSION
    }
}

/// Starts to answer programs and returns what ends their sessions.
pub fn start(events: Sender<SharingEvent>, wake: Wake, states: Arc<Mutex<AppStates>>) -> io::Result<PortalLink> {
    let (sender, errands) = mpsc::unbounded();
    let closer = PortalLink(sender);
    let screen_cast = ScreenCast {
        reporter: Reporter { events, wake },
        closer: closer.clone(),
        wishes: Mutex::default(),
    };
    thread::Builder::new()
        .name("sharing portal".to_owned())
        .spawn(move || {
            if let Err(error) = zbus::block_on(serve(screen_cast, states, errands)) {
                warn!(%error, "Programs cannot ask to see the screen");
            }
        })?;
    Ok(closer)
}

async fn serve(
    screen_cast: ScreenCast,
    states: Arc<Mutex<AppStates>>,
    mut errands: mpsc::UnboundedReceiver<Errand>,
) -> zbus::Result<()> {
    let background = BackgroundPortal {
        reporter: screen_cast.reporter.clone(),
        states,
    };
    let access = AccessPortal(screen_cast.reporter.clone());
    let pictures = PicturePortal(screen_cast.reporter.clone());
    let bus = connection::Builder::session()
        .serve_at(PATH, screen_cast)
        .serve_at(PATH, pictures)
        .serve_at(PATH, access)
        .serve_at(PATH, background)
        .name(NAME)
        .build()
        .await?;
    info!("Programs can ask to see the screen");
    let emitter = SignalEmitter::new(&bus, PATH)?;
    while let Some(errand) = errands.next().await {
        let done = match errand {
            Errand::End(ending) => end_session(&bus, &ending).await,
            Errand::AppsChanged => BackgroundPortal::running_applications_changed(&emitter).await,
        };
        if let Err(error) = done {
            warn!(%error, "Programs did not hear what changed");
        }
    }
    Ok(())
}

async fn end_session(bus: &Connection, ending: &Ending) -> zbus::Result<()> {
    let removed = bus.object_server().remove::<SessionObject, _>(&ending.session).await;
    // The program and the user may end a session at the same time, and only the first one counts.
    if matches!(removed, Err(zbus::Error::InterfaceNotFound)) {
        return Ok(());
    }
    removed?;
    if ending.is_news {
        let emitter = SignalEmitter::new(bus, &ending.session)?;
        SessionObject::closed(&emitter).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;

    use zbus::Guid;

    use super::*;

    #[test]
    fn a_program_gets_one_screen_unless_it_asks_for_more() {
        let wish = SourceOptions::default().wish();
        assert!(wish.takes_screens && !wish.takes_windows && !wish.takes_many && !wish.shows_pointer);
        let options = SourceOptions {
            types: Some(WINDOWS),
            multiple: Some(true),
            cursor_mode: Some(POINTER_DRAWN),
            ..SourceOptions::default()
        };
        let wish = options.wish();
        assert!(!wish.takes_screens && wish.takes_windows && wish.takes_many && wish.shows_pointer);
    }

    #[test]
    fn only_this_desktop_reads_what_it_remembers() {
        let shared = vec![
            Remembered::Screen("DP-1".to_owned()),
            Remembered::Window {
                app_id: "org.runome.Console".to_owned(),
                title: "Console".to_owned(),
            },
        ];
        let memory = memory_of(shared.clone()).expect("the data has a form");
        assert_eq!(remembered(Some(memory)), shared);
        let mut foreign = memory_of(shared).expect("the data has a form");
        foreign.0 = "GNOME".to_owned();
        assert!(remembered(Some(foreign)).is_empty());
        assert!(remembered(None).is_empty());
    }

    #[test]
    fn a_stream_that_fails_fails_the_whole_request() {
        let stream = |node| ChosenStream {
            node,
            is_window: false,
            position: Some((0, 0)),
            size: (1, 1),
        };
        let (ready, first) = oneshot::channel();
        ready.send(7).expect("the stream waits");
        let (failed, second) = oneshot::channel();
        drop(failed);
        let streams = zbus::block_on(described(vec![stream(first), stream(second)]));
        assert!(streams.is_none());
    }

    #[test]
    fn a_session_that_ends_twice_does_no_harm() {
        zbus::block_on(async {
            let (ours, theirs) = UnixStream::pair().expect("the computer has sockets");
            let guid = Guid::generate();
            let server = connection::Builder::unix_stream(ours).server(guid).p2p();
            let client = connection::Builder::unix_stream(theirs).p2p();
            let (server, client) = futures::try_join!(server.build(), client.build()).expect("both ends are here");
            let session = OwnedObjectPath::try_from("/session").expect("the path is valid");
            let (events, _received) = std::sync::mpsc::channel();
            let (sender, _endings) = mpsc::unbounded();
            let object = SessionObject {
                path: session.clone(),
                reporter: Reporter {
                    events,
                    wake: std::sync::Arc::new(|| {}),
                },
                closer: PortalLink(sender),
            };
            let old = server.object_server().at(&session, object).await;
            assert!(old.expect("the path is free").is_none());
            for is_news in [true, false, true] {
                let session = session.clone();
                end_session(&server, &Ending { session, is_news })
                    .await
                    .expect("the end is quiet");
            }
            drop(client);
        });
    }
}
