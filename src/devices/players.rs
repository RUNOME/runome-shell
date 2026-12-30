//! Passes the player keys on to the program that plays music or a video.

use std::{
    io,
    sync::mpsc::{Receiver, Sender, channel},
    thread,
};

use tracing::{debug, warn};
use zbus::{Connection, fdo::DBusProxy, names::OwnedBusName};

const PLAYER_PREFIX: &str = "org.mpris.MediaPlayer2.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayerCommand {
    PlayPause,
    Next,
    Previous,
    Stop,
    Rewind,
    FastForward,
    Repeat,
    Shuffle,
}

/// How far one press of a key goes in a track.
const SKIP_MICROSECONDS: i64 = 10_000_000;

#[zbus::proxy(
    interface = "org.mpris.MediaPlayer2.Player",
    default_path = "/org/mpris/MediaPlayer2"
)]
trait Player {
    fn play_pause(&self) -> zbus::Result<()>;
    fn next(&self) -> zbus::Result<()>;
    fn previous(&self) -> zbus::Result<()>;
    fn stop(&self) -> zbus::Result<()>;
    fn seek(&self, offset_microseconds: i64) -> zbus::Result<()>;
    #[zbus(property(emits_changed_signal = "false"))]
    fn loop_status(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn set_loop_status(&self, status: &str) -> zbus::Result<()>;
    #[zbus(property(emits_changed_signal = "false"))]
    fn shuffle(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn set_shuffle(&self, is_on: bool) -> zbus::Result<()>;
    #[zbus(property(emits_changed_signal = "false"))]
    fn playback_status(&self) -> zbus::Result<String>;
}

pub struct Players {
    commands: Sender<PlayerCommand>,
}

impl Players {
    pub fn start() -> io::Result<Self> {
        let (commands, received) = channel();
        thread::Builder::new()
            .name("players".to_owned())
            .spawn(move || serve(&received))?;
        Ok(Self { commands })
    }

    pub fn send(&self, command: PlayerCommand) {
        if self.commands.send(command).is_err() {
            warn!("The player keys do not work any more");
        }
    }
}

fn serve(commands: &Receiver<PlayerCommand>) {
    while let Ok(command) = commands.recv() {
        if let Err(error) = zbus::block_on(run(command)) {
            warn!(%error, ?command, "The player did not react");
        }
    }
}

/// Picks the player that plays right now, or else the first one.
async fn find_player(bus: &Connection) -> zbus::Result<Option<PlayerProxy<'static>>> {
    const PLAYING: &str = "Playing";
    let names: Vec<OwnedBusName> = DBusProxy::new(bus).await?.list_names().await?;
    let mut found = None;
    for name in names.into_iter().filter(|name| name.starts_with(PLAYER_PREFIX)) {
        let player = PlayerProxy::builder(bus).destination(name).build().await?;
        if player.playback_status().await.is_ok_and(|status| status == PLAYING) {
            return Ok(Some(player));
        }
        found.get_or_insert(player);
    }
    Ok(found)
}

async fn run(command: PlayerCommand) -> zbus::Result<()> {
    let bus = Connection::session().await?;
    let Some(player) = find_player(&bus).await? else {
        debug!("Nothing plays");
        return Ok(());
    };
    match command {
        PlayerCommand::PlayPause => player.play_pause().await,
        PlayerCommand::Next => player.next().await,
        PlayerCommand::Previous => player.previous().await,
        PlayerCommand::Stop => player.stop().await,
        PlayerCommand::Rewind => player.seek(-SKIP_MICROSECONDS).await,
        PlayerCommand::FastForward => player.seek(SKIP_MICROSECONDS).await,
        PlayerCommand::Repeat => {
            let next = match player.loop_status().await?.as_str() {
                "None" => "Playlist",
                "Playlist" => "Track",
                _ => "None",
            };
            player.set_loop_status(next).await
        }
        PlayerCommand::Shuffle => player.set_shuffle(!player.shuffle().await?).await,
    }
}
