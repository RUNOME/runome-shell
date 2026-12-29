//! Asks a separate program whether a password is right, so the desktop never handles login rules itself.

use std::{
    env,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, ExitStatus, Stdio},
    sync::mpsc::{Receiver, Sender, channel},
    thread,
};

use rmutter::Waker;
use tracing::error;
use zeroize::Zeroizing;

const PROGRAM: &str = "rnome-unlock";
const WRONG_PASSWORD: i32 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Right,
    /// Why the screen stays locked.
    Wrong(String),
}

/// Checks passwords one at a time in the background.
pub struct Unlocker {
    program: PathBuf,
    answers: Receiver<Answer>,
    sender: Sender<Answer>,
}

/// Finds the program next to this one or among the installed programs.
fn find_program() -> Option<PathBuf> {
    let own_folder = env::current_exe()
        .ok()
        .and_then(|program| program.parent().map(Path::to_owned));
    let path = env::var_os("PATH").unwrap_or_default();
    own_folder
        .into_iter()
        .chain(env::split_paths(&path))
        .map(|folder| folder.join(PROGRAM))
        .find(|program| program.is_file())
}

impl Unlocker {
    /// Returns nothing when passwords cannot be checked, because a locked screen could then never open.
    pub fn find() -> Option<Self> {
        find_program().map(Self::with_program)
    }

    fn with_program(program: PathBuf) -> Self {
        let (sender, answers) = channel();
        Self {
            program,
            answers,
            sender,
        }
    }

    pub fn check(&self, password: Zeroizing<String>, waker: Waker) {
        let (program, sender) = (self.program.clone(), self.sender.clone());
        let started = thread::Builder::new().name("unlock".to_owned()).spawn(move || {
            let answer = ask(&program, &password);
            if sender.send(answer).is_ok() {
                waker.wake();
            }
        });
        if let Err(error) = started
            && self.sender.send(failure(&error)).is_err()
        {
            error!("Nobody waits for the password check");
        }
    }

    pub fn answer(&self) -> Option<Answer> {
        self.answers.try_recv().ok()
    }
}

fn failure(error: &io::Error) -> Answer {
    error!(%error, "Could not check the password");
    Answer::Wrong("The password could not be checked. Try again.".to_owned())
}

fn run(program: &Path, password: &str) -> io::Result<(ExitStatus, String)> {
    let mut child = Command::new(program)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    // Closing the input tells the program that the password is complete.
    if let Some(mut input) = child.stdin.take() {
        input.write_all(password.as_bytes())?;
    }
    let output = child.wait_with_output()?;
    let message = String::from_utf8_lossy(&output.stdout).trim().replace('\n', " ");
    Ok((output.status, message))
}

fn ask(program: &Path, password: &str) -> Answer {
    match run(program, password) {
        Ok((status, _)) if status.success() => Answer::Right,
        Ok((status, message)) if status.code() == Some(WRONG_PASSWORD) => Answer::Wrong(if message.is_empty() {
            "That password did not work. Try again.".to_owned()
        } else {
            message
        }),
        Ok((status, _)) => failure(&io::Error::other(format!("{PROGRAM} ended with {status}"))),
        Err(error) => failure(&error),
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, os::unix::fs::PermissionsExt};

    use super::*;

    /// Writes a program that accepts only the word "open".
    fn fake_program(name: &str, on_wrong: &str) -> PathBuf {
        let file = env::temp_dir().join(format!("{name}-{}", std::process::id()));
        let script = format!("#!/bin/sh\nread -r word\n[ \"$word\" = open ] && exit 0\n{on_wrong}\n");
        fs::write(&file, script).expect("the folder for temporary files is writable");
        fs::set_permissions(&file, fs::Permissions::from_mode(0o700)).expect("the file is ours");
        file
    }

    #[test]
    fn only_a_clean_success_opens_the_screen() {
        let program = fake_program("rnome-unlock-refuses", "echo Locked for a minute; exit 1");
        assert_eq!(ask(&program, "open"), Answer::Right);
        assert_eq!(ask(&program, "wrong"), Answer::Wrong("Locked for a minute".to_owned()));
        fs::remove_file(program).expect("the file is ours");
    }

    #[test]
    fn a_crash_keeps_the_screen_locked() {
        let program = fake_program("rnome-unlock-crashes", "kill -9 $$");
        assert!(matches!(ask(&program, "wrong"), Answer::Wrong(_)));
        fs::remove_file(program).expect("the file is ours");
        assert!(matches!(ask(Path::new("/nonexistent"), "open"), Answer::Wrong(_)));
    }
}
