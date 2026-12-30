//! Records a video of a screen, a part of it or a window.

use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use futures::channel::oneshot;
use jiff::{Timestamp, ZonedDateTime};
use rmutter::{Compositor, ShareId, ShareSource};
use rtk::Rect;
use rustix::process::{Pid, Signal, kill_process};
use tracing::{debug, warn};

use crate::{
    notifications::{Action, DEFAULT_ACTION, Notification, Urgency},
    permission::Wake,
    sharing::stream::{self, RunningStream},
};

const PROGRAM: &str = "gst-launch-1.0";
/// Encodes while the pictures come in, with small text still readable.
const VIDEO_ENCODER: &str = "vp8enc deadline=1 cpu-used=16 min-quantizer=4 max-quantizer=17 static-threshold=1000 \
    threads=4 keyframe-max-dist=150 buffer-size=20000 end-usage=cq target-bitrate=20000000";
/// A number no program gets, next to the one for pictures.
pub const NOTIFICATION_ID: u32 = u32::MAX - 1;
/// How often a video that is being finished is looked at.
const FINISH_CHECK: Duration = Duration::from_millis(100);
/// How long the last pictures may take to be written.
const TIME_TO_FINISH: Duration = Duration::from_secs(15);
const SECONDS_PER_MINUTE: u64 = 60;

/// What the user wants a video of.
#[derive(Clone, Debug, PartialEq)]
pub struct Wish {
    pub source: ShareSource,
    /// The recorded part of the screen in pixels, or nothing for all of it.
    pub part: Option<Part>,
    pub shows_pointer: bool,
}

/// How many pixels are left out at each side.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Part {
    left: u32,
    right: u32,
    top: u32,
    bottom: u32,
}

impl Part {
    /// Returns the part of a screen that an area covers, where the picture has a size in pixels.
    pub fn new(area: Rect, screen: Rect, (width_px, height_px): (u32, u32)) -> Self {
        let scale = width_px as f32 / screen.width.max(1.0);
        let distance = |length: f32, most: u32| ((length * scale).round().max(0.0) as u32).min(most.saturating_sub(1));
        Self {
            left: distance(area.x - screen.x, width_px),
            right: distance(screen.right() - area.right(), width_px),
            top: distance(area.y - screen.y, height_px),
            bottom: distance(screen.bottom() - area.bottom(), height_px),
        }
    }
}

/// A video that is recorded or finished right now.
struct Recording {
    share: ShareId,
    /// Ends the pictures together with the video.
    _stream: RunningStream,
    /// The number of the stream, until the writer is started with it.
    node: Option<oneshot::Receiver<u32>>,
    writer: Option<Child>,
    part: Option<Part>,
    file: PathBuf,
    started: Instant,
    stopped: Option<Instant>,
}

#[derive(Default)]
pub struct Recorder {
    recording: Option<Recording>,
}

/// Lists the steps that turn the pictures into a file.
fn arguments(node: u32, part: Option<Part>, file: &Path) -> Vec<String> {
    let part = part.unwrap_or_default();
    let steps = [
        format!("pipewiresrc path={node} do-timestamp=true keepalive-time=1000 resend-last=true provide-clock=false"),
        "videoconvert".to_owned(),
        format!(
            "videocrop left={} right={} top={} bottom={}",
            part.left, part.right, part.top, part.bottom
        ),
        "queue".to_owned(),
        VIDEO_ENCODER.to_owned(),
        "queue".to_owned(),
        "webmmux".to_owned(),
    ];
    let mut arguments = vec!["--quiet".to_owned(), "--eos-on-shutdown".to_owned()];
    for step in steps {
        arguments.extend(step.split_whitespace().map(str::to_owned));
        arguments.push("!".to_owned());
    }
    arguments.push("filesink".to_owned());
    arguments.push(format!("location={}", file.display()));
    arguments
}

fn new_file() -> io::Result<PathBuf> {
    let folder = user_folder("XDG_VIDEOS_DIR", "Videos")?.join("Screencasts");
    fs::create_dir_all(&folder)?;
    let name = ZonedDateTime::now().strftime("Screencast From %Y-%m-%d %H-%M-%S");
    free_name(&folder, &name.to_string(), "webm")
}

/// Returns the first name in a folder that no file has.
pub fn free_name(folder: &Path, name: &str, ending: &str) -> io::Result<PathBuf> {
    (1..)
        .map(|number| match number {
            1 => folder.join(format!("{name}.{ending}")),
            _ => folder.join(format!("{name} ({number}).{ending}")),
        })
        .find(|file| !file.exists())
        .ok_or_else(|| io::Error::other("there is no free name"))
}

/// Returns a folder of the user, such as the one for pictures, by its name in the list of folders.
pub fn user_folder(key: &str, usual: &str) -> io::Result<PathBuf> {
    let home = env::var_os("HOME").ok_or_else(|| io::Error::other("the home folder is not known"))?;
    let home = PathBuf::from(home);
    let config = env::var_os("XDG_CONFIG_HOME").map_or_else(|| home.join(".config"), PathBuf::from);
    let folders = fs::read_to_string(config.join("user-dirs.dirs")).unwrap_or_default();
    let named = folders
        .lines()
        .filter_map(|line| line.trim().split_once('='))
        .find_map(|(name, folder)| (name == key).then(|| folder.trim_matches('"')));
    Ok(match named {
        Some(name) => match name.strip_prefix("$HOME/") {
            Some(inside) => home.join(inside),
            None => PathBuf::from(name),
        },
        None => home.join(usual),
    })
}

fn start_writer(node: u32, part: Option<Part>, file: &Path) -> io::Result<Child> {
    let started = Command::new(PROGRAM)
        .args(arguments(node, part, file))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn();
    started.map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => io::Error::other("GStreamer is not installed"),
        _ => error,
    })
}

/// Asks a writer to finish its file.
fn ask_to_finish(writer: &Child) {
    let sent = Pid::from_child(writer);
    if let Err(error) = kill_process(sent, Signal::INT) {
        debug!(%error, "The video is finished already");
    }
}

impl Recorder {
    /// Returns how long the video is, unless none is being recorded.
    pub fn length(&self, now: Instant) -> Option<Duration> {
        let recording = self
            .recording
            .as_ref()
            .filter(|recording| recording.stopped.is_none())?;
        Some(now.saturating_duration_since(recording.started))
    }

    /// Returns when the recording has to be looked at again.
    pub fn until_change(&self) -> Option<Duration> {
        let recording = self.recording.as_ref()?;
        let is_waiting = recording.stopped.is_some() || recording.writer.is_none();
        Some(if is_waiting {
            FINISH_CHECK
        } else {
            Duration::from_secs(1)
        })
    }

    pub fn start(&mut self, compositor: &mut Compositor, wish: Wish, wake: Wake) -> io::Result<()> {
        if self.recording.is_some() {
            return Err(io::Error::other("another video is not finished yet"));
        }
        let size_px = compositor.share_size_px(&wish.source);
        let size_px = size_px.ok_or_else(|| io::Error::other("the screen or window is gone"))?;
        let file = new_file()?;
        let ended = wake.clone();
        let new = stream::start(size_px, wake, move || ended())?;
        let share = compositor.share(wish.source, wish.shows_pointer, Box::new(new.frames));
        self.recording = Some(Recording {
            share,
            _stream: new.stream,
            node: Some(new.node),
            writer: None,
            part: wish.part,
            file,
            started: Instant::now(),
            stopped: None,
        });
        Ok(())
    }

    pub fn stop(&mut self) {
        if let Some(recording) = self.recording.as_mut().filter(|recording| recording.stopped.is_none()) {
            recording.stopped = Some(Instant::now());
            if let Some(writer) = &recording.writer {
                ask_to_finish(writer);
            }
        }
    }

    /// Goes on with the recording and returns the file once it is finished.
    pub fn follow(&mut self, compositor: &mut Compositor) -> Option<io::Result<PathBuf>> {
        let recording = self.recording.as_mut()?;
        let result = recording.step()?;
        let recording = self.recording.take()?;
        compositor.stop_sharing(recording.share);
        Some(result.map(|()| recording.file))
    }
}

impl Recording {
    /// Returns how the recording ended, or nothing while it goes on.
    fn step(&mut self) -> Option<io::Result<()>> {
        if let Some(node) = &mut self.node {
            match node.try_recv() {
                Ok(None) if self.stopped.is_some() => return Some(Err(io::Error::other("it was too short"))),
                Ok(None) => return None,
                Err(_) => return Some(Err(io::Error::other("PipeWire does not run"))),
                Ok(Some(number)) => {
                    self.node = None;
                    match start_writer(number, self.part, &self.file) {
                        Ok(writer) => self.writer = Some(writer),
                        Err(error) => return Some(Err(error)),
                    }
                    self.started = Instant::now();
                }
            }
        }
        let writer = self.writer.as_mut()?;
        match writer.try_wait() {
            Ok(None) => {}
            Ok(Some(status)) => return Some(self.finished(status.success())),
            Err(error) => return Some(Err(error)),
        }
        let is_stuck = self.stopped.is_some_and(|stopped| stopped.elapsed() > TIME_TO_FINISH);
        if is_stuck && let Err(error) = writer.kill() {
            warn!(%error, "The program that writes the video does not end");
        }
        None
    }

    fn finished(&self, is_fine: bool) -> io::Result<()> {
        let has_content = fs::metadata(&self.file).is_ok_and(|file| file.len() > 0);
        if has_content && (is_fine || self.stopped.is_some()) {
            return Ok(());
        }
        if self.file.exists() {
            fs::remove_file(&self.file)?;
        }
        Err(io::Error::other(
            "GStreamer could not write it, which needs its good plugins and the one for PipeWire",
        ))
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        // The writer finishes the file by itself after the desktop is gone.
        self.stop();
    }
}

/// Writes a length the way players do.
pub fn length_text(length: Duration) -> String {
    let seconds = length.as_secs();
    format!("{}:{:02}", seconds / SECONDS_PER_MINUTE, seconds % SECONDS_PER_MINUTE)
}

/// Returns the message that tells the user where the video is.
pub fn notification(result: &io::Result<PathBuf>) -> Notification {
    let (title, body, actions) = match result {
        Ok(file) => {
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            let show = Action {
                key: DEFAULT_ACTION.to_owned(),
                label: String::new(),
            };
            ("Screencast Recorded", format!("{name} is in Videos."), vec![show])
        }
        Err(error) => ("The Screencast Was Not Recorded", error.to_string(), Vec::new()),
    };
    Notification {
        id: NOTIFICATION_ID,
        app_name: "Screencast".to_owned(),
        app_id: None,
        icon: "camera-video".to_owned(),
        image: None,
        title: title.to_owned(),
        body,
        actions,
        urgency: Urgency::Normal,
        is_transient: false,
        is_resident: false,
        arrived: Timestamp::now(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_is_measured_in_pixels_from_each_side() {
        let screen = Rect::new(1600.0, 0.0, 960.0, 540.0);
        let area = Rect::new(1610.0, 20.0, 900.0, 500.0);
        let part = Part::new(area, screen, (1920, 1080));
        assert_eq!((part.left, part.right, part.top, part.bottom), (20, 100, 40, 40));
        assert_eq!(Part::new(screen, screen, (1920, 1080)), Part::default());
    }

    #[test]
    fn a_file_name_with_spaces_stays_one_argument() {
        let file = Path::new("/home/ada/Videos/Screencast From 1.webm");
        let arguments = arguments(42, None, file);
        assert_eq!(
            arguments.last().map(String::as_str),
            Some("location=/home/ada/Videos/Screencast From 1.webm")
        );
        assert!(arguments.contains(&"path=42".to_owned()));
    }

    #[test]
    fn lengths_look_like_in_a_player() {
        assert_eq!(length_text(Duration::from_secs(5)), "0:05");
        assert_eq!(length_text(Duration::from_secs(3671)), "61:11");
    }
}
