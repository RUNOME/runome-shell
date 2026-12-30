//! Talks to the program that started this desktop, on its own thread so the screen never waits.

use std::{
    io,
    sync::mpsc::{Receiver, Sender, channel},
    thread,
};

use rmutter::Waker;
use tracing::{error, info, warn};
use zbus::Connection;

/// How the user can leave.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    LogOut,
    Restart,
    PowerOff,
}

impl Ending {
    pub fn name(self) -> &'static str {
        match self {
            Ending::LogOut => "Log Out",
            Ending::Restart => "Restart",
            Ending::PowerOff => "Power Off",
        }
    }
}

/// Why the session did not end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A program asked not to be interrupted.
    Busy(String),
    Failed(String),
}

enum Request {
    Ready(Vec<(&'static str, String)>),
    End { ending: Ending, is_forced: bool },
    Suspend,
}

#[zbus::proxy(
    interface = "org.gnome.SessionManager",
    default_service = "org.gnome.SessionManager",
    default_path = "/org/gnome/SessionManager"
)]
trait SessionManager {
    fn setenv(&self, variable: &str, value: &str) -> zbus::Result<()>;
}

#[zbus::proxy(
    interface = "org.runome.SessionManager",
    default_service = "org.gnome.SessionManager",
    default_path = "/org/gnome/SessionManager"
)]
trait ShellSession {
    fn shell_ready(&self) -> zbus::Result<()>;
    fn log_out(&self, is_forced: bool) -> zbus::Result<()>;
    fn restart(&self, is_forced: bool) -> zbus::Result<()>;
    fn power_off(&self, is_forced: bool) -> zbus::Result<()>;
}

#[zbus::proxy(
    interface = "org.freedesktop.login1.Manager",
    default_service = "org.freedesktop.login1",
    default_path = "/org/freedesktop/login1"
)]
trait LoginManager {
    fn suspend(&self, is_interactive: bool) -> zbus::Result<()>;
}

pub struct SessionLink {
    requests: Sender<Request>,
    refusals: Receiver<Refusal>,
}

impl SessionLink {
    pub fn start(waker: Waker) -> io::Result<Self> {
        let (requests, received) = channel();
        let (sender, refusals) = channel();
        thread::Builder::new()
            .name("session".to_owned())
            .spawn(move || serve(&received, &sender, &waker))?;
        Ok(Self { requests, refusals })
    }

    /// Says that programs can start, and which variables lead them here.
    pub fn report_ready(&self, variables: Vec<(&'static str, String)>) {
        self.send(Request::Ready(variables));
    }

    pub fn end(&self, ending: Ending, is_forced: bool) {
        self.send(Request::End { ending, is_forced });
    }

    pub fn suspend(&self) {
        self.send(Request::Suspend);
    }

    /// Returns why the last request to end the session was refused, once that is known.
    pub fn refusal(&self) -> Option<Refusal> {
        self.refusals.try_recv().ok()
    }

    fn send(&self, request: Request) {
        if self.requests.send(request).is_err() {
            error!("The link to the session is gone");
        }
    }
}

fn serve(requests: &Receiver<Request>, refusals: &Sender<Refusal>, waker: &Waker) {
    while let Ok(request) = requests.recv() {
        match request {
            Request::Ready(variables) => match zbus::block_on(report_ready(&variables)) {
                Ok(()) => info!("The session knows that the desktop is ready"),
                Err(error) => error!(%error, "Could not tell the session that the desktop is ready"),
            },
            Request::Suspend => {
                if let Err(error) = zbus::block_on(suspend()) {
                    warn!(%error, "Could not suspend the computer");
                }
            }
            Request::End { ending, is_forced } => {
                let Err(error) = zbus::block_on(end(ending, is_forced)) else {
                    continue;
                };
                warn!(%error, ?ending, "The session did not end");
                if refusals.send(refusal(&error)).is_err() {
                    return;
                }
                waker.wake();
            }
        }
    }
}

async fn report_ready(variables: &[(&str, String)]) -> zbus::Result<()> {
    let bus = Connection::session().await?;
    let manager = SessionManagerProxy::new(&bus).await?;
    for (name, value) in variables {
        manager.setenv(name, value).await?;
    }
    ShellSessionProxy::new(&bus).await?.shell_ready().await
}

async fn end(ending: Ending, is_forced: bool) -> zbus::Result<()> {
    let bus = Connection::session().await?;
    let session = ShellSessionProxy::new(&bus).await?;
    match ending {
        Ending::LogOut => session.log_out(is_forced).await,
        Ending::Restart => session.restart(is_forced).await,
        Ending::PowerOff => session.power_off(is_forced).await,
    }
}

async fn suspend() -> zbus::Result<()> {
    const MAY_ASK_FOR_PASSWORD: bool = true;
    let bus = Connection::system().await?;
    LoginManagerProxy::new(&bus).await?.suspend(MAY_ASK_FOR_PASSWORD).await
}

fn refusal(error: &zbus::Error) -> Refusal {
    if let zbus::Error::FDO(known) = error
        && let zbus::fdo::Error::AccessDenied(reason) = known.as_ref()
    {
        return Refusal::Busy(reason.clone());
    }
    Refusal::Failed(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_busy_program_is_not_a_failure() {
        let busy = zbus::fdo::Error::AccessDenied("Files is busy: copying".to_owned());
        let expected = Refusal::Busy("Files is busy: copying".to_owned());
        assert_eq!(refusal(&zbus::Error::FDO(Box::new(busy))), expected);
        assert!(matches!(refusal(&zbus::Error::InvalidReply), Refusal::Failed(_)));
    }
}
