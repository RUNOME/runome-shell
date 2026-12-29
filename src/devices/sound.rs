//! The volume of the speakers and whether the microphone listens.

use std::{
    ffi::CString,
    fs, io,
    io::BufReader,
    os::unix::net::UnixStream,
    sync::mpsc::{Receiver, Sender, channel},
    thread,
    time::Duration,
};

use pulseaudio::protocol::{
    self, AuthParams, AuthReply, ChannelVolume, Command, CommandReply, GetSinkInfo, GetSourceInfo, Prop, Props,
    ProtocolError, SetClientNameReply, SetDeviceMuteParams, SetDeviceVolumeParams, SinkInfo, SourceInfo,
    SubscriptionMask, Volume,
};
use rmutter::Waker;
use tracing::{debug, info, warn};

/// How long to wait before looking for the sound service again.
const RETRY_INTERVAL: Duration = Duration::from_secs(5);
/// The service refuses a cookie of another length, even when it does not check what is in it.
const COOKIE_BYTES: usize = 256;
const SPEAKER: &str = "@DEFAULT_SINK@";
const MICROPHONE: &str = "@DEFAULT_SOURCE@";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Level {
    /// The volume from 0 to 1, or more when it is amplified.
    pub volume: f32,
    pub is_muted: bool,
}

impl Level {
    fn new(volume: &ChannelVolume, is_muted: bool) -> Self {
        Self {
            volume: loudest(volume) as f32 / Volume::NORM.as_u32() as f32,
            is_muted,
        }
    }

    pub fn is_silent(self) -> bool {
        self.is_muted || self.volume <= 0.0
    }

    pub fn symbol(self) -> &'static str {
        const LOW: f32 = 1.0 / 3.0;
        const MEDIUM: f32 = 2.0 / 3.0;
        match self.volume {
            _ if self.is_silent() => "audio-volume-muted-symbolic",
            volume if volume <= LOW => "audio-volume-low-symbolic",
            volume if volume <= MEDIUM => "audio-volume-medium-symbolic",
            _ => "audio-volume-high-symbolic",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SoundState {
    pub speaker: Option<Level>,
    pub microphone: Option<Level>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Request {
    Volume(f32),
    SpeakerMuted(bool),
    MicrophoneMuted(bool),
}

pub struct Sound {
    state: SoundState,
    states: Receiver<SoundState>,
    requests: Sender<Request>,
}

impl Sound {
    pub fn start(waker: Waker) -> io::Result<Self> {
        let (sender, states) = channel();
        let (requests, received) = channel();
        thread::Builder::new()
            .name("sound watch".to_owned())
            .spawn(move || watch(&sender, &waker))?;
        thread::Builder::new()
            .name("sound".to_owned())
            .spawn(move || serve(&received))?;
        Ok(Self {
            state: SoundState::default(),
            states,
            requests,
        })
    }

    pub fn refresh(&mut self) {
        if let Some(state) = self.states.try_iter().last() {
            self.state = state;
        }
    }

    pub fn state(&self) -> SoundState {
        self.state
    }

    /// Changes the volume and makes the speakers audible.
    pub fn set_volume(&mut self, volume: f32) {
        let Some(speaker) = &mut self.state.speaker else {
            return;
        };
        let was_muted = std::mem::replace(&mut speaker.is_muted, false);
        speaker.volume = volume.clamp(0.0, 1.0);
        let volume = speaker.volume;
        self.send(Request::Volume(volume));
        if was_muted {
            self.send(Request::SpeakerMuted(false));
        }
    }

    pub fn toggle_speaker(&mut self) {
        if let Some(speaker) = &mut self.state.speaker {
            speaker.is_muted = !speaker.is_muted;
            let is_muted = speaker.is_muted;
            self.send(Request::SpeakerMuted(is_muted));
        }
    }

    pub fn toggle_microphone(&mut self) {
        if let Some(microphone) = &mut self.state.microphone {
            microphone.is_muted = !microphone.is_muted;
            let is_muted = microphone.is_muted;
            self.send(Request::MicrophoneMuted(is_muted));
        }
    }

    fn send(&self, request: Request) {
        if self.requests.send(request).is_err() {
            warn!("The volume cannot be changed any more");
        }
    }
}

fn loudest(volume: &ChannelVolume) -> u32 {
    volume.channels().iter().map(Volume::as_u32).max().unwrap_or_default()
}

/// Changes the volume of every channel and keeps the balance between them.
fn scaled(old: &ChannelVolume, volume: f32) -> ChannelVolume {
    let target = volume * Volume::NORM.as_u32() as f32;
    let loudest = loudest(old) as f32;
    let mut new = ChannelVolume::empty();
    for channel in old.channels() {
        let share = if loudest > 0.0 {
            channel.as_u32() as f32 / loudest
        } else {
            1.0
        };
        new.push(Volume::from_u32_clamped((target * share).round() as u32));
    }
    new
}

/// A connection that asks one thing at a time.
struct Server {
    socket: BufReader<UnixStream>,
    version: u16,
    sequence: u32,
}

impl Server {
    fn connect() -> Result<Self, ProtocolError> {
        let missing = || io::Error::new(io::ErrorKind::NotFound, "no sound service runs");
        let path = pulseaudio::socket_path_from_env().ok_or_else(missing)?;
        let mut server = Self {
            socket: BufReader::new(UnixStream::connect(path)?),
            version: protocol::MAX_VERSION,
            sequence: 0,
        };
        let cookie = pulseaudio::cookie_path_from_env().and_then(|path| fs::read(path).ok());
        let reply: AuthReply = server.ask(&Command::Auth(AuthParams {
            version: protocol::MAX_VERSION,
            supports_shm: false,
            supports_memfd: false,
            cookie: cookie.unwrap_or_else(|| vec![0; COOKIE_BYTES]),
        }))?;
        server.version = reply.version.min(protocol::MAX_VERSION);
        let mut properties = Props::new();
        properties.set(Prop::ApplicationName, c"rnome-shell");
        let _: SetClientNameReply = server.ask(&Command::SetClientName(properties))?;
        Ok(server)
    }

    fn send(&mut self, command: &Command) -> Result<(), ProtocolError> {
        self.sequence += 1;
        protocol::write_command_message(self.socket.get_mut(), self.sequence, command, self.version)
    }

    fn ask<R: CommandReply>(&mut self, command: &Command) -> Result<R, ProtocolError> {
        self.send(command)?;
        protocol::read_reply_message(&mut self.socket, self.version).map(|(_, reply)| reply)
    }

    fn order(&mut self, command: &Command) -> Result<(), ProtocolError> {
        self.send(command)?;
        protocol::read_ack_message(&mut self.socket).map(|_| ())
    }

    fn speaker(&mut self) -> Result<SinkInfo, ProtocolError> {
        self.ask(&Command::GetSinkInfo(GetSinkInfo {
            index: None,
            name: device(SPEAKER),
        }))
    }

    fn microphone(&mut self) -> Result<SourceInfo, ProtocolError> {
        self.ask(&Command::GetSourceInfo(GetSourceInfo {
            index: None,
            name: device(MICROPHONE),
        }))
    }

    fn state(&mut self) -> Result<SoundState, ProtocolError> {
        let speaker = optional(self.speaker())?;
        let microphone = optional(self.microphone())?;
        Ok(SoundState {
            speaker: speaker.map(|speaker| Level::new(&speaker.cvolume, speaker.muted)),
            microphone: microphone.map(|microphone| Level::new(&microphone.cvolume, microphone.muted)),
        })
    }

    fn apply(&mut self, request: Request) -> Result<(), ProtocolError> {
        let muted = |name, is_muted| SetDeviceMuteParams {
            device_index: None,
            device_name: device(name),
            mute: is_muted,
        };
        let command = match request {
            Request::Volume(volume) => Command::SetSinkVolume(SetDeviceVolumeParams {
                device_index: None,
                device_name: device(SPEAKER),
                volume: scaled(&self.speaker()?.cvolume, volume),
            }),
            Request::SpeakerMuted(is_muted) => Command::SetSinkMute(muted(SPEAKER, is_muted)),
            Request::MicrophoneMuted(is_muted) => Command::SetSourceMute(muted(MICROPHONE, is_muted)),
        };
        self.order(&command)
    }
}

fn device(name: &str) -> Option<CString> {
    CString::new(name).ok()
}

/// Turns the refusal of the service into nothing, which happens when there is no such device.
fn optional<T>(answer: Result<T, ProtocolError>) -> Result<Option<T>, ProtocolError> {
    match answer {
        Ok(value) => Ok(Some(value)),
        Err(ProtocolError::ServerError(_)) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Reports every change until the connection breaks or nobody listens.
fn follow(states: &Sender<SoundState>, waker: &Waker) -> Result<(), ProtocolError> {
    let mut questions = Server::connect()?;
    let mut events = Server::connect()?;
    let watched = SubscriptionMask::SINK | SubscriptionMask::SOURCE | SubscriptionMask::SERVER;
    events.order(&Command::Subscribe(watched))?;
    info!("Following the sound service");
    let mut last = None;
    loop {
        let state = questions.state()?;
        if last != Some(state) {
            last = Some(state);
            if states.send(state).is_err() {
                return Ok(());
            }
            waker.wake();
        }
        protocol::read_command_message(&mut events.socket, events.version)?;
    }
}

fn watch(states: &Sender<SoundState>, waker: &Waker) {
    while let Err(error) = follow(states, waker) {
        debug!(%error, "Waiting for the sound service");
        if states.send(SoundState::default()).is_err() {
            return;
        }
        thread::sleep(RETRY_INTERVAL);
    }
}

/// Drops volumes that a later one replaces, since moving a slider sends many.
fn without_old_volumes(requests: Vec<Request>) -> Vec<Request> {
    let is_volume = |request: &Request| matches!(request, Request::Volume(_));
    let last = requests.iter().rposition(is_volume);
    let kept = requests.into_iter().enumerate();
    kept.filter(|(index, request)| !is_volume(request) || Some(*index) == last)
        .map(|(_, request)| request)
        .collect()
}

fn serve(requests: &Receiver<Request>) {
    let mut server = None;
    while let Ok(first) = requests.recv() {
        let waiting = std::iter::once(first).chain(requests.try_iter()).collect();
        for request in without_old_volumes(waiting) {
            let connected = server.take().map_or_else(Server::connect, Ok);
            let applied = connected.and_then(|mut connection| {
                connection.apply(request)?;
                Ok(connection)
            });
            match applied {
                Ok(connection) => server = Some(connection),
                // The next request connects again.
                Err(error) => warn!(%error, ?request, "The sound service refused a change"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn volume(channels: &[u32]) -> ChannelVolume {
        let mut volume = ChannelVolume::empty();
        for channel in channels {
            volume.push(Volume::from_u32_clamped(*channel));
        }
        volume
    }

    #[test]
    fn the_balance_stays() {
        let full = Volume::NORM.as_u32();
        let changed = scaled(&volume(&[full, full / 2]), 0.5);
        assert_eq!(changed, volume(&[full / 2, full / 4]));
        assert_eq!(scaled(&volume(&[0, 0]), 1.0), volume(&[full, full]));
    }

    #[test]
    fn only_the_last_volume_counts() {
        let requests = vec![Request::Volume(0.1), Request::SpeakerMuted(false), Request::Volume(0.3)];
        let expected = [Request::SpeakerMuted(false), Request::Volume(0.3)];
        assert_eq!(without_old_volumes(requests), expected);
    }

    #[test]
    fn a_muted_speaker_looks_silent() {
        let level = Level {
            volume: 0.9,
            is_muted: true,
        };
        assert_eq!(level.symbol(), "audio-volume-muted-symbolic");
        assert_eq!(
            Level {
                is_muted: false,
                ..level
            }
            .symbol(),
            "audio-volume-high-symbolic"
        );
    }
}
