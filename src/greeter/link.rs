//! The connection to the login manager.

use std::{
    io::{self, BufReader},
    os::unix::net::UnixStream,
    path::Path,
    sync::mpsc::{Receiver, channel},
    thread,
};

use rdm::messages::{FromGreeter, ToGreeter, receive, send};
use rmutter::Waker;
use tracing::warn;

pub struct ManagerLink {
    stream: UnixStream,
    /// Messages, where nothing means that the manager is gone.
    messages: Receiver<Option<ToGreeter>>,
}

impl ManagerLink {
    pub fn connect(socket: &Path, waker: Waker) -> io::Result<Self> {
        let stream = UnixStream::connect(socket)?;
        let mut from = BufReader::new(stream.try_clone()?);
        let (sender, messages) = channel();
        thread::Builder::new().name("login manager".to_owned()).spawn(move || {
            loop {
                let message = receive::<ToGreeter>(&mut from).unwrap_or_else(|error| {
                    warn!(%error, "The login manager cannot be understood");
                    None
                });
                let is_last = message.is_none();
                if sender.send(message).is_err() || is_last {
                    break;
                }
                waker.wake();
            }
            waker.wake();
        })?;
        Ok(Self { stream, messages })
    }

    /// Returns the next message, where the inner nothing means that the manager is gone.
    pub fn message(&self) -> Option<Option<ToGreeter>> {
        self.messages.try_recv().ok()
    }

    pub fn send(&mut self, message: &FromGreeter) {
        if let Err(error) = send(&mut self.stream, message) {
            warn!(%error, "The login manager does not listen any more");
        }
    }
}
