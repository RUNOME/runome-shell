//! Sends pictures to other programs through PipeWire.

use std::{cell::RefCell, io, rc::Rc, sync::Arc, thread};

use futures::channel::oneshot;
use pipewire::{
    self as pw,
    channel::{Receiver, Sender, channel},
    main_loop::MainLoopRc,
    properties::properties,
    spa::{
        self,
        buffer::Data,
        param::{
            ParamType,
            format::{FormatProperties, MediaSubtype, MediaType},
            video::{VideoFormat, VideoInfoRaw},
        },
        pod::{ChoiceValue, Object, Pod, Property, PropertyFlags, Value, object, property, serialize::PodSerializer},
        utils::{Choice, ChoiceEnum, ChoiceFlags, Direction, Fraction, Id, Rectangle, SpaTypes},
    },
    stream::{Stream, StreamFlags, StreamRc, StreamState},
};
use rustix::time::{ClockId, clock_gettime};
use tracing::{debug, warn};

use super::frames::{Command, Exchange, Frames, SharedPicture};
use crate::permission::Wake;

const PIXEL_BYTES: u32 = 4;
const NANOS_PER_SECOND: i64 = 1_000_000_000;
const MAX_FRAMES_PER_SECOND: u32 = 30;
/// How many pictures may be on their way at once.
const BUFFERS: ChoiceEnum<i32> = ChoiceEnum::Range {
    default: 4,
    min: 2,
    max: 8,
};

type Failure = Box<dyn std::error::Error>;

/// A stream that ends when this is dropped.
pub struct RunningStream(Sender<Command>);

impl Drop for RunningStream {
    fn drop(&mut self) {
        // A stream that ended already has nobody to tell.
        self.0.send(Command::Stop).unwrap_or_default();
    }
}

/// A stream, the place for its pictures and the number other programs find it by.
pub struct NewStream {
    pub stream: RunningStream,
    pub frames: Frames,
    pub node: oneshot::Receiver<u32>,
}

/// Starts a stream that calls a function at its end, whatever the reason.
pub fn start(size_px: (u32, u32), wake: Wake, ended: impl FnOnce() + Send + 'static) -> io::Result<NewStream> {
    let (commands, received) = channel();
    let (ready, node) = oneshot::channel();
    let exchange = Arc::new(Exchange::default());
    let sender = Sending {
        exchange: exchange.clone(),
        wake,
        ready: Some(ready),
        picture: SharedPicture::default(),
        has_news: false,
        sent_count: 0,
        offered_px: size_px,
        agreed_px: None,
    };
    let own_commands = commands.clone();
    thread::Builder::new()
        .name("screen sharing".to_owned())
        .spawn(move || {
            let exchange = sender.exchange.clone();
            if let Err(error) = run(sender, received, own_commands) {
                warn!(%error, "The screen could not be shared");
            }
            exchange.set_watched(false);
            ended();
        })?;
    Ok(NewStream {
        stream: RunningStream(commands.clone()),
        frames: Frames {
            exchange,
            commands,
            spare: SharedPicture::default(),
        },
        node,
    })
}

/// What the thread of a stream knows.
struct Sending {
    exchange: Arc<Exchange>,
    wake: Wake,
    /// Used once the stream has its number.
    ready: Option<oneshot::Sender<u32>>,
    picture: SharedPicture,
    /// Whether the picture was not sent yet.
    has_news: bool,
    sent_count: u64,
    offered_px: (u32, u32),
    /// The picture size the watching program agreed to.
    agreed_px: Option<(u32, u32)>,
}

fn serialized(object: Object) -> Result<Vec<u8>, Failure> {
    let (written, _) = PodSerializer::serialize(io::Cursor::new(Vec::new()), &Value::Object(object))?;
    Ok(written.into_inner())
}

/// Describes the pictures: one size, and a new one whenever something changes.
fn picture_format((width, height): (u32, u32)) -> Result<Vec<u8>, Failure> {
    let rate = |num: u32| Fraction { num, denom: 1 };
    serialized(object!(
        SpaTypes::ObjectParamFormat,
        ParamType::EnumFormat,
        property!(FormatProperties::MediaType, Id, MediaType::Video),
        property!(FormatProperties::MediaSubtype, Id, MediaSubtype::Raw),
        property!(FormatProperties::VideoFormat, Id, VideoFormat::RGBx),
        property!(FormatProperties::VideoSize, Rectangle, Rectangle { width, height }),
        property!(FormatProperties::VideoFramerate, Fraction, rate(0)),
        property!(
            FormatProperties::VideoMaxFramerate,
            Choice,
            Range,
            Fraction,
            rate(MAX_FRAMES_PER_SECOND),
            rate(1),
            rate(MAX_FRAMES_PER_SECOND)
        ),
    ))
}

/// Describes the memory for pictures of a size.
fn buffer_format((width, height): (u32, u32)) -> Result<Vec<u8>, Failure> {
    let stride = i32::try_from(width * PIXEL_BYTES)?;
    let size = i32::try_from(width * height * PIXEL_BYTES)?;
    let memory = 1 << spa::sys::SPA_DATA_MemFd;
    let entry = |key, value| Property {
        key,
        flags: PropertyFlags::empty(),
        value,
    };
    let choice = |values| Value::Choice(ChoiceValue::Int(Choice(ChoiceFlags::empty(), values)));
    let kinds = ChoiceEnum::Flags {
        default: memory,
        flags: vec![memory],
    };
    serialized(Object {
        type_: SpaTypes::ObjectParamBuffers.as_raw(),
        id: ParamType::Buffers.as_raw(),
        properties: vec![
            entry(spa::sys::SPA_PARAM_BUFFERS_buffers, choice(BUFFERS)),
            entry(spa::sys::SPA_PARAM_BUFFERS_blocks, Value::Int(1)),
            entry(spa::sys::SPA_PARAM_BUFFERS_size, Value::Int(size)),
            entry(spa::sys::SPA_PARAM_BUFFERS_stride, Value::Int(stride)),
            entry(spa::sys::SPA_PARAM_BUFFERS_dataType, choice(kinds)),
        ],
    })
}

/// Describes the room for the time of each picture.
fn header_format() -> Result<Vec<u8>, Failure> {
    let entry = |key, value| Property {
        key,
        flags: PropertyFlags::empty(),
        value,
    };
    let size = i32::try_from(size_of::<spa::sys::spa_meta_header>())?;
    serialized(Object {
        type_: SpaTypes::ObjectParamMeta.as_raw(),
        id: ParamType::Meta.as_raw(),
        properties: vec![
            entry(spa::sys::SPA_PARAM_META_type, Value::Id(Id(spa::sys::SPA_META_Header))),
            entry(spa::sys::SPA_PARAM_META_size, Value::Int(size)),
        ],
    })
}

fn update(stream: &Stream, descriptions: &[Vec<u8>]) -> Result<(), Failure> {
    let pods = descriptions.iter().map(|description| Pod::from_bytes(description));
    let mut pods = pods.collect::<Option<Vec<_>>>().ok_or("the format is not valid")?;
    Ok(stream.update_params(&mut pods)?)
}

/// Notes when a picture was made, without which programs that record it cannot tell how long it lasts.
#[expect(unsafe_code, reason = "the library can only read these notes")]
fn note_time(buffer: *mut pw::sys::pw_buffer, number: u64) {
    let now = clock_gettime(ClockId::Monotonic);
    // SAFETY: PipeWire lends the buffer to this thread until it is queued, and the size of the note is checked.
    unsafe {
        let place = spa::sys::spa_buffer_find_meta_data(
            (*buffer).buffer,
            spa::sys::SPA_META_Header,
            size_of::<spa::sys::spa_meta_header>(),
        );
        if let Some(header) = place.cast::<spa::sys::spa_meta_header>().as_mut() {
            header.flags = 0;
            header.offset = 0;
            header.pts = now.tv_sec * NANOS_PER_SECOND + now.tv_nsec;
            header.dts_offset = 0;
            header.seq = number;
        }
    }
}

/// Memory for one picture, which goes to the watching program when this is dropped.
struct LentBuffer<'a> {
    stream: &'a Stream,
    buffer: *mut pw::sys::pw_buffer,
}

impl<'a> LentBuffer<'a> {
    #[expect(unsafe_code, reason = "the library hides the buffer that the time is noted in")]
    fn take(stream: &'a Stream) -> Option<Self> {
        // SAFETY: The stream is connected, and an empty result is checked.
        let buffer = unsafe { stream.dequeue_raw_buffer() };
        (!buffer.is_null()).then_some(Self { stream, buffer })
    }

    #[expect(unsafe_code, reason = "the library hides the buffer that the time is noted in")]
    fn data(&mut self) -> Option<&mut Data> {
        // SAFETY: The buffer stays valid until it is queued, and Data has the layout of the entries.
        unsafe {
            let inner = (*self.buffer).buffer.as_mut()?;
            (inner.n_datas > 0).then(|| inner.datas.cast::<Data>().as_mut())?
        }
    }
}

impl Drop for LentBuffer<'_> {
    #[expect(unsafe_code, reason = "the library hides the buffer that the time is noted in")]
    fn drop(&mut self) {
        // SAFETY: The buffer came from the same stream and is not used afterwards.
        unsafe { self.stream.queue_raw_buffer(self.buffer) }
    }
}

impl Sending {
    fn state_changed(&mut self, stream: &Stream, state: &StreamState) {
        debug!(?state, "The shared screen changed its state");
        let is_connected = matches!(state, StreamState::Paused | StreamState::Streaming);
        if let Some(ready) = self.ready.take_if(|_| is_connected)
            && ready.send(stream.node_id()).is_err()
        {
            debug!("Nobody waits for the shared screen anymore");
        }
        self.exchange.set_watched(*state == StreamState::Streaming);
        // The desktop draws a first picture even if nothing changes on it.
        (self.wake)();
    }

    /// Prepares memory for the picture size the watching program agreed to.
    fn format_changed(&mut self, stream: &Stream, format: &Pod) -> Result<(), Failure> {
        let mut video = VideoInfoRaw::new();
        video.parse(format)?;
        let size_px = (video.size().width, video.size().height);
        self.agreed_px = Some(size_px);
        update(stream, &[buffer_format(size_px)?, header_format()?])
    }

    /// Sends the newest picture if it was not sent and there is memory for it.
    fn send(&mut self, stream: &Stream) -> Result<(), Failure> {
        self.has_news |= self.exchange.take(&mut self.picture);
        if !self.has_news {
            return Ok(());
        }
        let size_px = self.picture.size_px;
        if size_px != self.offered_px {
            self.offered_px = size_px;
            return update(stream, &[picture_format(size_px)?]);
        }
        if self.agreed_px != Some(size_px) {
            return Ok(());
        }
        let Some(mut buffer) = LentBuffer::take(stream) else {
            return Ok(());
        };
        let data = buffer.data().ok_or("the memory has no place")?;
        let pixels = &self.picture.pixels_rgba;
        let place = data.data().and_then(|memory| memory.get_mut(..pixels.len()));
        place.ok_or("the memory is too small")?.copy_from_slice(pixels);
        let chunk = data.chunk_mut();
        *chunk.offset_mut() = 0;
        *chunk.size_mut() = u32::try_from(pixels.len())?;
        *chunk.stride_mut() = i32::try_from(size_px.0 * PIXEL_BYTES)?;
        self.sent_count += 1;
        note_time(buffer.buffer, self.sent_count);
        self.has_news = false;
        Ok(())
    }
}

/// Reports a mistake that costs only one picture.
fn report(result: Result<(), Failure>) {
    if let Err(error) = result {
        warn!(%error, "A shared picture was lost");
    }
}

/// Sends pictures until the stream is stopped or PipeWire ends.
fn run(sending: Sending, commands: Receiver<Command>, own_commands: Sender<Command>) -> Result<(), Failure> {
    pw::init();
    let main_loop = MainLoopRc::new(None)?;
    let context = pw::context::ContextRc::new(&main_loop, None)?;
    let core = context.connect_rc(None)?;
    let format = picture_format(sending.offered_px)?;
    let properties = properties! {
        *pw::keys::NODE_DESCRIPTION => "Shared Screen",
    };
    let stream = StreamRc::new(core.clone(), "runome-screen-sharing", properties)?;
    let sending = Rc::new(RefCell::new(sending));
    let problem = Rc::new(RefCell::new(None));

    let (stopping, seen_problem) = (main_loop.clone(), problem.clone());
    let _core_listener = core
        .add_listener_local()
        .error(move |object, _, _, message| {
            if object != pw::core::PW_ID_CORE {
                warn!(message, "PipeWire reported a problem");
                return;
            }
            *seen_problem.borrow_mut() = Some(message.to_owned());
            stopping.quit();
        })
        .register();
    let (stopping, seen_problem) = (main_loop.clone(), problem.clone());
    let _listener = stream
        .add_local_listener_with_user_data(sending.clone())
        .state_changed(move |stream, sending, _, state| {
            sending.borrow_mut().state_changed(stream, &state);
            if let StreamState::Error(message) = state {
                *seen_problem.borrow_mut() = Some(message);
                stopping.quit();
            }
        })
        .param_changed(|stream, sending, id, format| {
            if let Some(format) = format.filter(|_| id == ParamType::Format.as_raw()) {
                report(sending.borrow_mut().format_changed(stream, format));
            }
        })
        .add_buffer(move |_, _, _| {
            // The picture that waited for this memory can go once all of it is there.
            own_commands.send(Command::Frame).unwrap_or_default();
        })
        .process(|stream, sending| {
            // While a picture is being sent there is nothing else to do.
            if let Ok(mut sending) = sending.try_borrow_mut() {
                report(sending.send(stream));
            }
        })
        .register()?;
    let pod = Pod::from_bytes(&format).ok_or("the format is not valid")?;
    let flags = StreamFlags::DRIVER | StreamFlags::MAP_BUFFERS;
    stream.connect(Direction::Output, None, flags, &mut [pod])?;
    let stopping = main_loop.clone();
    let _commands = commands.attach(main_loop.loop_(), move |command| match command {
        Command::Frame => report(sending.borrow_mut().send(&stream)),
        Command::Stop => stopping.quit(),
    });
    main_loop.run();
    let problem = problem.borrow_mut().take();
    problem.map_or(Ok(()), |message| Err(message.into()))
}
