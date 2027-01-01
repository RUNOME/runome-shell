//! Talks to the program of polkit that checks the password of an administrator.

use std::{
    io::{self, BufRead, BufReader, Read, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc::{Receiver, Sender, channel},
    thread,
};

use tracing::{debug, warn};

use super::{Wake, login_rules};

const SOCKET: &str = "/run/polkit/agent-helper.socket";
/// Where distributions without the socket keep the program.
const PROGRAMS: [&str; 4] = [
    "/run/wrappers/bin/polkit-agent-helper-1",
    "/usr/lib/polkit-1/polkit-agent-helper-1",
    "/usr/libexec/polkit-agent-helper-1",
    "/usr/libexec/polkit-1/polkit-agent-helper-1",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HelperMessage {
    Question {
        text: String,
        is_secret: bool,
    },
    /// Something the login rules want the user to know.
    Note(String),
    Finished {
        is_right: bool,
    },
}

/// Where the helper can be reached.
#[derive(Clone, Debug)]
pub struct HelperPlaces {
    pub socket: PathBuf,
    pub programs: Vec<PathBuf>,
    /// The folders with the login rules that the helper follows.
    pub rules: Vec<PathBuf>,
}

impl Default for HelperPlaces {
    fn default() -> Self {
        Self {
            socket: SOCKET.into(),
            programs: PROGRAMS.map(PathBuf::from).to_vec(),
            rules: login_rules::folders(),
        }
    }
}

/// One attempt to log in, which ends when this is dropped.
pub struct Helper {
    input: Box<dyn Write>,
    messages: Receiver<HelperMessage>,
}

/// Tells the helper that nothing more comes once it is dropped.
struct SocketInput(UnixStream);

impl Write for SocketInput {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

impl Drop for SocketInput {
    fn drop(&mut self) {
        if let Err(error) = self.0.shutdown(Shutdown::Both) {
            debug!(%error, "The password helper was gone already");
        }
    }
}

impl Helper {
    pub fn start(places: &HelperPlaces, account: &str, cookie: &str, wake: Wake) -> io::Result<Self> {
        if [account, cookie].iter().any(|text| text.contains('\n')) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the request has a line break in it",
            ));
        }
        let (sender, messages) = channel();
        let mut input: Box<dyn Write> = match UnixStream::connect(&places.socket) {
            Ok(stream) => {
                let output = stream.try_clone()?;
                let mut input = SocketInput(stream);
                writeln!(input, "{account}")?;
                listen(output, sender, wake, || {})?;
                Box::new(input)
            }
            Err(error) => {
                debug!(%error, "Starting the password helper without its socket");
                start_program(&places.programs, account, sender, wake)?
            }
        };
        writeln!(input, "{cookie}")?;
        Ok(Self { input, messages })
    }

    pub fn message(&self) -> Option<HelperMessage> {
        self.messages.try_recv().ok()
    }

    pub fn answer(&mut self, text: &str) -> io::Result<()> {
        self.input.write_all(text.as_bytes())?;
        self.input.write_all(b"\n")
    }
}

fn start_program(
    programs: &[PathBuf],
    account: &str,
    sender: Sender<HelperMessage>,
    wake: Wake,
) -> io::Result<Box<dyn Write>> {
    let missing = || io::Error::new(io::ErrorKind::NotFound, "polkit-agent-helper-1 is not installed");
    let program: &Path = programs.iter().find(|program| program.is_file()).ok_or_else(missing)?;
    let mut child = Command::new(program)
        .arg(account)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let pipes = child.stdin.take().zip(child.stdout.take());
    let (input, output) = pipes.ok_or_else(|| io::Error::other("the password helper has no pipes"))?;
    listen(output, sender, wake, move || {
        if let Err(error) = child.wait() {
            warn!(%error, "Lost the password helper");
        }
    })?;
    Ok(Box::new(input))
}

/// Passes on what the helper says until it ends.
fn listen(
    output: impl Read + Send + 'static,
    sender: Sender<HelperMessage>,
    wake: Wake,
    ended: impl FnOnce() + Send + 'static,
) -> io::Result<()> {
    let read = move || {
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            let message = parse(&line);
            let is_last = matches!(message, HelperMessage::Finished { .. });
            if sender.send(message).is_err() || is_last {
                break;
            }
            wake();
        }
        // After an answer nobody reads this, and without one it means that the helper failed.
        let is_heard = sender.send(HelperMessage::Finished { is_right: false }).is_ok();
        if is_heard {
            wake();
        }
        ended();
    };
    thread::Builder::new().name("password helper".to_owned()).spawn(read)?;
    Ok(())
}

fn parse(line: &str) -> HelperMessage {
    let (kind, text) = line.split_once(' ').unwrap_or((line, ""));
    let text = || unescape(text).trim().to_owned();
    match kind {
        "PAM_PROMPT_ECHO_OFF" | "PAM_PROMPT_ECHO_ON" => HelperMessage::Question {
            text: text(),
            is_secret: kind == "PAM_PROMPT_ECHO_OFF",
        },
        "PAM_ERROR_MSG" | "PAM_TEXT_INFO" => HelperMessage::Note(text()),
        "SUCCESS" => HelperMessage::Finished { is_right: true },
        "FAILURE" => HelperMessage::Finished { is_right: false },
        _ => {
            warn!(kind, "The password helper said something unknown");
            HelperMessage::Finished { is_right: false }
        }
    }
}

/// Undoes the C escapes of the helper, where line breaks become spaces.
fn unescape(text: &str) -> String {
    const OCTAL: u32 = 8;
    const MAX_DIGITS: usize = 3;
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&byte, after)) = rest.split_first() {
        rest = after;
        let Some((&escaped, after)) = rest.split_first().filter(|_| byte == b'\\') else {
            bytes.push(byte);
            continue;
        };
        let count = rest
            .iter()
            .take(MAX_DIGITS)
            .take_while(|digit| matches!(digit, b'0'..=b'7'))
            .count();
        if count > 0 {
            let (digits, after) = rest.split_at(count);
            let number = digits
                .iter()
                .fold(0, |number, digit| number * OCTAL + u32::from(digit - b'0'));
            bytes.push(number.to_le_bytes()[0]);
            rest = after;
            continue;
        }
        bytes.push(match escaped {
            b'n' | b't' | b'r' | b'b' | b'f' | b'v' => b' ',
            other => other,
        });
        rest = after;
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_of_the_helper_are_understood() {
        let question = |text: &str, is_secret| HelperMessage::Question {
            text: text.to_owned(),
            is_secret,
        };
        assert_eq!(parse("PAM_PROMPT_ECHO_OFF Password: "), question("Password:", true));
        assert_eq!(parse("PAM_PROMPT_ECHO_ON Code"), question("Code", false));
        assert_eq!(parse("PAM_TEXT_INFO "), HelperMessage::Note(String::new()));
        assert_eq!(parse("SUCCESS"), HelperMessage::Finished { is_right: true });
        assert_eq!(parse("SUCCESSFUL"), HelperMessage::Finished { is_right: false });
        assert_eq!(parse(""), HelperMessage::Finished { is_right: false });
    }

    #[test]
    fn escaped_text_reads_as_it_was_written() {
        assert_eq!(unescape(r"Contrase\303\261a"), "Contraseña");
        assert_eq!(unescape(r#"one\ntwo \"three\" \\"#), r#"one two "three" \"#);
        assert_eq!(unescape(r"ends with \"), r"ends with \");
    }

    #[test]
    fn a_line_break_cannot_smuggle_in_another_line() {
        let places = HelperPlaces::default();
        let refused = Helper::start(&places, "root\nother", "1", std::sync::Arc::new(|| {}));
        assert!(refused.is_err_and(|error| error.kind() == io::ErrorKind::InvalidInput));
    }
}
