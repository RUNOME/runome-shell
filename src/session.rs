//! Talks to the program that started this desktop, on its own thread so the screen never waits.

use std::{
    fs, io,
    sync::mpsc::{Receiver, Sender, channel},
    thread,
    time::Duration,
};

use rmutter::Waker;
use tracing::{error, info, warn};
use zbus::{Connection, OwnedObjectPath, connection::Builder};

/// How long another service may take to answer before the next request gets its turn.
const PATIENCE: Duration = Duration::from_secs(25);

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
    SwitchUser,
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

/// What both GDM and the login manager of this desktop offer.
#[zbus::proxy(
    interface = "org.gnome.DisplayManager.LocalDisplayFactory",
    default_service = "org.gnome.DisplayManager",
    default_path = "/org/gnome/DisplayManager/LocalDisplayFactory"
)]
trait LoginScreens {
    fn create_transient_display(&self) -> zbus::Result<OwnedObjectPath>;
}

/// Returns whether the text lists more than one account of a person.
fn lists_several_people(accounts: &str) -> bool {
    const NUMBERS: std::ops::Range<u32> = 1000..60000;
    const CLOSED_SHELLS: [&str; 2] = ["/nologin", "/false"];
    let is_person = |line: &&str| {
        let fields: Vec<&str> = line.split(':').collect();
        let [_, _, number, .., shell] = fields[..] else {
            return false;
        };
        let has_number = number.parse().is_ok_and(|number| NUMBERS.contains(&number));
        has_number && !CLOSED_SHELLS.iter().any(|closed| shell.ends_with(closed))
    };
    accounts.lines().filter(is_person).count() > 1
}

/// Returns whether somebody else has an account on this computer.
pub fn has_other_users() -> bool {
    const ACCOUNTS_FILE: &str = "/etc/passwd";
    fs::read_to_string(ACCOUNTS_FILE).is_ok_and(|accounts| lists_several_people(&accounts))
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

    /// Shows the login screen while this desktop keeps running.
    pub fn switch_user(&self) {
        self.send(Request::SwitchUser);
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
            Request::SwitchUser => {
                if let Err(error) = zbus::block_on(show_login_screen()) {
                    warn!(%error, "The login screen does not appear");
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
    let bus = Builder::system().method_timeout(PATIENCE).build().await?;
    LoginManagerProxy::new(&bus).await?.suspend(MAY_ASK_FOR_PASSWORD).await
}

async fn show_login_screen() -> zbus::Result<()> {
    let bus = Builder::system().method_timeout(PATIENCE).build().await?;
    LoginScreensProxy::new(&bus).await?.create_transient_display().await?;
    Ok(())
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

    #[test]
    fn services_are_not_other_people() {
        let amy = "amy:x:1000:1000:Amy:/home/amy:/bin/bash\n";
        let services = "root:x:0:0::/root:/bin/bash\nweb:x:1001:1001::/srv:/usr/bin/nologin\nbroken\n";
        assert!(!lists_several_people(&format!("{amy}{services}")));
        assert!(lists_several_people(&format!(
            "{amy}{services}bob:x:1002:1002::/home/bob:/bin/zsh\n"
        )));
    }
}
