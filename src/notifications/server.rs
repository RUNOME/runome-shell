//! Receives messages from programs over D-Bus and tells programs what the user did.

use std::{
    collections::HashMap,
    io,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    thread,
};

use futures::{
    StreamExt,
    channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded},
};
use jiff::Timestamp;
use rmutter::Waker;
use rtk::{Color, Pixmap};
use tracing::{error, info, warn};
use zbus::{Connection, OwnedVariant, Variant, connection, fdo::RequestNameFlags, object_server::SignalEmitter};

use super::{Action, CloseReason, Notification, Urgency, text};

const BUS_NAME: &str = "org.freedesktop.Notifications";
const OBJECT_PATH: &str = "/org/freedesktop/Notifications";

pub enum NotificationEvent {
    /// A new message, or a new version of one with the same number.
    Shown(Box<Notification>),
    ClosedByProgram(u32),
}

enum Report {
    Closed(u32, CloseReason),
    ActionInvoked(u32, String),
}

/// The bus name and the connection to the programs.
pub struct NotificationServer {
    events: Receiver<NotificationEvent>,
    reports: UnboundedSender<Report>,
}

impl NotificationServer {
    pub fn start(waker: Waker) -> io::Result<Self> {
        let (sender, events) = channel();
        let (reports, received) = unbounded();
        let service = Service {
            next_id: AtomicU32::new(1),
            events: sender,
            wake: Box::new(move || waker.wake()),
        };
        thread::Builder::new().name("notifications".to_owned()).spawn(move || {
            if let Err(error) = zbus::block_on(connect_and_serve(service, received)) {
                warn!(%error, "This desktop does not show notifications");
            }
        })?;
        Ok(Self { events, reports })
    }

    pub fn event(&self) -> Option<NotificationEvent> {
        self.events.try_recv().ok()
    }

    pub fn closed(&self, id: u32, reason: CloseReason) {
        self.report(Report::Closed(id, reason));
    }

    pub fn action_invoked(&self, id: u32, key: &str) {
        self.report(Report::ActionInvoked(id, key.to_owned()));
    }

    fn report(&self, report: Report) {
        if self.reports.unbounded_send(report).is_err() {
            error!("The connection to the programs is gone");
        }
    }
}

struct Service {
    next_id: AtomicU32,
    events: Sender<NotificationEvent>,
    wake: Box<dyn Fn() + Send + Sync>,
}

/// A picture as programs send it.
#[derive(Variant, OwnedVariant)]
struct ImageData {
    width_px: i32,
    height_px: i32,
    row_bytes: i32,
    has_alpha: bool,
    bits_per_sample: i32,
    channels: i32,
    data: Vec<u8>,
}

impl ImageData {
    /// Returns nothing when the numbers do not fit the data.
    fn picture(&self) -> Option<Pixmap> {
        const MAX_SIDE_PX: u32 = 2048;
        const SUPPORTED_BITS: i32 = 8;
        let width_px = u32::try_from(self.width_px).ok().filter(|side| *side <= MAX_SIDE_PX)?;
        let height_px = u32::try_from(self.height_px).ok().filter(|side| *side <= MAX_SIDE_PX)?;
        let row_bytes = usize::try_from(self.row_bytes).ok().filter(|bytes| *bytes > 0)?;
        let channels: usize = if self.has_alpha { 4 } else { 3 };
        if self.bits_per_sample != SUPPORTED_BITS || usize::try_from(self.channels) != Ok(channels) {
            return None;
        }
        let used_bytes = width_px as usize * channels;
        let mut picture = Pixmap::new(width_px, height_px)?;
        let rows = picture.pixels_mut().chunks_mut(width_px as usize);
        for (row, pixels) in rows.enumerate() {
            let start = row * row_bytes;
            let colors = self.data.get(start..start + used_bytes)?.chunks(channels);
            for (pixel, color) in pixels.iter_mut().zip(colors) {
                let alpha = color.get(3).copied().unwrap_or(u8::MAX);
                *pixel = Color::from_channels(color[0], color[1], color[2], alpha).premultiplied();
            }
        }
        Some(picture)
    }
}

type Hints = HashMap<String, OwnedVariant>;

fn text_hint(hints: &Hints, name: &str) -> Option<String> {
    let value = hints.get(name)?;
    value.downcast_ref::<String>().ok().filter(|text| !text.is_empty())
}

fn is_hint_set(hints: &Hints, name: &str) -> bool {
    hints
        .get(name)
        .is_some_and(|value| value.downcast_ref::<bool>().unwrap_or(false))
}

fn image_hint(hints: &mut Hints) -> Option<Pixmap> {
    // Older programs use the older names.
    let value = ["image-data", "image_data", "icon_data"]
        .iter()
        .find_map(|name| hints.remove(*name))?;
    ImageData::try_from(value).ok()?.picture()
}

fn urgency(hints: &Hints) -> Urgency {
    match hints.get("urgency").and_then(|value| value.downcast_ref::<u8>().ok()) {
        Some(0) => Urgency::Low,
        Some(2) => Urgency::Critical,
        _ => Urgency::Normal,
    }
}

/// Programs name icons either plainly or as the address of a file.
fn icon_name(name: &str) -> String {
    name.strip_prefix("file://").unwrap_or(name).to_owned()
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Service {
    #[expect(clippy::too_many_arguments, reason = "every notification service takes these")]
    fn notify(
        &self,
        app_name: &str,
        replaces_id: u32,
        app_icon: &str,
        summary: &str,
        body: &str,
        actions: Vec<String>,
        mut hints: Hints,
        _expire_timeout: i32,
    ) -> u32 {
        let id = if replaces_id == 0 {
            self.next_id.fetch_add(1, Ordering::Relaxed)
        } else {
            replaces_id
        };
        let image = image_hint(&mut hints).map(Arc::new);
        let icon = text_hint(&hints, "image-path").unwrap_or_else(|| app_icon.to_owned());
        let notification = Notification {
            id,
            app_name: text::limited(app_name),
            app_id: text_hint(&hints, "desktop-entry"),
            icon: icon_name(&icon),
            image,
            title: text::limited(summary),
            body: text::limited(&text::plain(body)),
            actions: actions
                .as_chunks::<2>()
                .0
                .iter()
                .map(|[key, label]| Action {
                    key: key.clone(),
                    label: text::limited(label),
                })
                .collect(),
            urgency: urgency(&hints),
            is_transient: is_hint_set(&hints, "transient"),
            is_resident: is_hint_set(&hints, "resident"),
            arrived: Timestamp::now(),
        };
        self.send(NotificationEvent::Shown(Box::new(notification)));
        id
    }

    fn close_notification(&self, id: u32) {
        self.send(NotificationEvent::ClosedByProgram(id));
    }

    fn get_capabilities(&self) -> Vec<&'static str> {
        vec![
            "actions",
            "body",
            "body-markup",
            "icon-static",
            "persistence",
            "resident",
        ]
    }

    fn get_server_information(&self) -> (&'static str, &'static str, &'static str, &'static str) {
        const SPECIFICATION: &str = "1.2";
        ("runome-shell", "RUNOME", env!("CARGO_PKG_VERSION"), SPECIFICATION)
    }

    #[zbus(signal)]
    async fn notification_closed(emitter: &SignalEmitter<'_>, id: u32, reason: u32) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn action_invoked(emitter: &SignalEmitter<'_>, id: u32, action_key: &str) -> zbus::Result<()>;
}

impl Service {
    fn send(&self, event: NotificationEvent) {
        if self.events.send(event).is_ok() {
            (self.wake)();
        }
    }
}

/// Takes the name of the service unless another desktop already shows notifications.
async fn connect_and_serve(service: Service, reports: UnboundedReceiver<Report>) -> zbus::Result<()> {
    let bus = connection::Builder::session()
        .serve_at(OBJECT_PATH, service)
        .build()
        .await?;
    bus.request_name_with_flags(BUS_NAME, RequestNameFlags::DO_NOT_QUEUE)
        .await?;
    info!("Showing notifications");
    serve(&bus, reports).await
}

/// Answers programs until the shell ends, and passes on what the user does.
async fn serve(bus: &Connection, mut reports: UnboundedReceiver<Report>) -> zbus::Result<()> {
    let emitter = SignalEmitter::new(bus, OBJECT_PATH)?;
    while let Some(report) = reports.next().await {
        let sent = match report {
            Report::Closed(id, reason) => Service::notification_closed(&emitter, id, reason as u32).await,
            Report::ActionInvoked(id, key) => Service::action_invoked(&emitter, id, &key).await,
        };
        if let Err(error) = sent {
            warn!(%error, "A program does not know what happened to its notification");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{os::unix::net::UnixStream, time::Duration};

    use super::*;

    fn image(row_bytes: i32, data: Vec<u8>) -> ImageData {
        ImageData {
            width_px: 1,
            height_px: 2,
            row_bytes,
            has_alpha: false,
            bits_per_sample: 8,
            channels: 3,
            data,
        }
    }

    #[test]
    fn rows_of_pictures_may_have_unused_bytes() {
        let picture = image(4, vec![255, 0, 0, 9, 0, 255, 0])
            .picture()
            .expect("the picture is valid");
        assert_eq!(picture.data(), &[255, 0, 0, 255, 0, 255, 0, 255]);
    }

    #[test]
    fn pictures_with_wrong_sizes_are_refused() {
        assert!(image(4, vec![255, 0, 0]).picture().is_none());
        assert!(image(-4, vec![0; 8]).picture().is_none());
        let huge = ImageData {
            width_px: i32::MAX,
            ..image(4, Vec::new())
        };
        assert!(huge.picture().is_none());
    }

    fn service() -> (Service, Receiver<NotificationEvent>) {
        let (sender, events) = channel();
        let service = Service {
            next_id: AtomicU32::new(1),
            events: sender,
            wake: Box::new(|| {}),
        };
        (service, events)
    }

    #[test]
    fn programs_get_answers_while_nothing_else_happens() {
        let (ours, theirs) = UnixStream::pair().expect("sockets are available");
        let (service, _events) = service();
        let (_reports, received) = unbounded();
        thread::spawn(move || {
            zbus::block_on(async {
                let bus = connection::Builder::unix_stream(ours)
                    .server(zbus::Guid::generate())
                    .p2p()
                    .serve_at(OBJECT_PATH, service)
                    .build()
                    .await?;
                serve(&bus, received).await
            })
        });
        let (answer, answers) = channel();
        thread::spawn(move || {
            let capabilities = zbus::block_on(async {
                let bus = connection::Builder::unix_stream(theirs).p2p().build().await?;
                let reply = bus
                    .call_method(None::<&str>, OBJECT_PATH, Some(BUS_NAME), "GetCapabilities", &())
                    .await?;
                reply.body().deserialize::<Vec<String>>()
            });
            answer.send(capabilities).expect("the test still runs");
        });
        let capabilities = answers
            .recv_timeout(Duration::from_secs(5))
            .expect("the service answers");
        assert!(capabilities.expect("the call works").contains(&"actions".to_owned()));
    }

    #[test]
    fn messages_get_new_numbers_unless_they_replace_one() {
        let (service, events) = service();
        let actions = vec!["default".to_owned(), "Open".to_owned(), "odd".to_owned()];
        let send = |replaces, hints| service.notify("Mail", replaces, "", "Hi", "<b>x</b>", actions.clone(), hints, -1);
        let first = send(0, Hints::new());
        assert_ne!(first, send(0, Hints::new()));
        let hints = Hints::from([("urgency".to_owned(), OwnedVariant::from(2_u8))]);
        assert_eq!(first, send(first, hints));
        let Some(NotificationEvent::Shown(last)) = events.try_iter().last() else {
            panic!("the message arrived");
        };
        assert_eq!((last.body.as_str(), last.urgency), ("x", Urgency::Critical));
        assert_eq!(last.actions.len(), 1);
    }
}
