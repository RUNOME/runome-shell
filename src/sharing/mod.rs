//! Lets other programs see a screen or window, but only what the user chose and only until the user stops it.

mod chooser;
mod frames;
mod portal;
mod stream;

use std::{
    collections::VecDeque,
    io,
    sync::mpsc::{Receiver, Sender, channel},
};

use rmutter::{Compositor, KeyPress, ShareId, ShareSource, Texture};
use rtk::{Size, apps::AppSystem};
use tracing::{error, info};

use self::{
    chooser::{Chooser, Content},
    portal::{ChosenStream, SessionCloser, ShareRequest, SharingEvent},
    stream::RunningStream,
};
use crate::{
    painter::{Cached, Painter},
    permission::Wake,
    scene::Scene,
    targets::Target,
};

/// Something that a program sees right now.
struct ActiveShare {
    session: String,
    number: u64,
    id: ShareId,
    /// Ends the stream together with the share.
    _stream: RunningStream,
}

/// The question of one program.
struct Question {
    request: ShareRequest,
    chooser: Chooser,
}

pub struct Sharing {
    events: Receiver<SharingEvent>,
    sender: Sender<SharingEvent>,
    wake: Wake,
    closer: SessionCloser,
    waiting: VecDeque<ShareRequest>,
    question: Option<Question>,
    picture: Cached<Content>,
    active: Vec<ActiveShare>,
    last_number: u64,
}

impl Sharing {
    pub fn start(wake: Wake) -> io::Result<Self> {
        let (sender, events) = channel();
        let closer = portal::start(sender.clone(), wake.clone())?;
        Ok(Self {
            events,
            sender,
            wake,
            closer,
            waiting: VecDeque::new(),
            question: None,
            picture: Cached::default(),
            active: Vec::new(),
            last_number: 0,
        })
    }

    pub fn is_asking(&self) -> bool {
        self.question.is_some()
    }

    /// Returns whether another program sees something right now.
    pub fn is_active(&self) -> bool {
        !self.active.is_empty()
    }

    /// Follows the programs and returns whether a new question opened, which only happens when there is room for one.
    pub fn follow(&mut self, compositor: &mut Compositor, apps: &AppSystem, has_room: bool) -> bool {
        while let Ok(event) = self.events.try_recv() {
            match event {
                SharingEvent::Asked(request) => self.waiting.push_back(request),
                SharingEvent::Withdrawn(handle) => self.forget(|request| request.handle == handle),
                SharingEvent::SessionClosed(session) => {
                    self.forget(|request| request.session == session);
                    self.stop(compositor, |share| share.session == session);
                }
                SharingEvent::StreamEnded(number) => self.stream_ended(compositor, number),
            }
        }
        let is_new = self.question.is_none() && has_room && self.open_next(apps);
        if let Some(question) = &mut self.question {
            question
                .chooser
                .update(chooser::choices(compositor, question.request.wish));
        }
        is_new
    }

    fn open_next(&mut self, apps: &AppSystem) -> bool {
        self.question = self.waiting.pop_front().map(|request| {
            let asker = chooser::asker_name(&request.app_id, apps);
            Question {
                chooser: Chooser::new(asker, request.wish.takes_many),
                request,
            }
        });
        self.question.is_some()
    }

    fn forget(&mut self, is_over: impl Fn(&ShareRequest) -> bool) {
        self.waiting.retain(|request| !is_over(request));
        self.question.take_if(|question| is_over(&question.request));
    }

    fn stop(&mut self, compositor: &mut Compositor, is_over: impl Fn(&ActiveShare) -> bool) {
        for share in self.active.extract_if(.., |share| is_over(share)) {
            compositor.stop_sharing(share.id);
        }
    }

    /// Ends a session once nothing is left to see in it.
    fn stream_ended(&mut self, compositor: &mut Compositor, number: u64) {
        let ended = self.active.iter().find(|share| share.number == number);
        let Some(session) = ended.map(|share| share.session.clone()) else {
            return;
        };
        self.stop(compositor, |share| share.number == number);
        if !self.active.iter().any(|share| share.session == session) {
            self.closer.close(&session);
        }
    }

    /// Ends everything that programs see and tells them.
    pub fn stop_all(&mut self, compositor: &mut Compositor) {
        let mut sessions: Vec<String> = self.active.iter().map(|share| share.session.clone()).collect();
        sessions.dedup();
        self.stop(compositor, |_| true);
        for session in sessions {
            self.closer.close(&session);
        }
    }

    pub fn cancel(&mut self) {
        // The program hears of it because its request is dropped.
        self.question = None;
        // The next request may wait already.
        (self.wake)();
    }

    pub fn choose(&mut self, number: usize) {
        if let Some(question) = &mut self.question {
            question.chooser.choose(number);
        }
    }

    pub fn scroll(&mut self, is_down: bool) {
        if let Some(question) = &mut self.question {
            question.chooser.scroll(is_down);
        }
    }

    pub fn key(&mut self, press: KeyPress) {
        if let Some(question) = &mut self.question {
            question.chooser.key(press);
        }
    }

    /// Shares what the user chose, unless nothing is chosen yet.
    pub fn confirm(&mut self, compositor: &mut Compositor) {
        let has_choice = |question: &mut Question| !question.chooser.selected().is_empty();
        let Some(question) = self.question.take_if(has_choice) else {
            return;
        };
        let request = question.request;
        let mut streams = Vec::new();
        for source in question.chooser.selected() {
            match self.share(compositor, source, &request) {
                Ok(stream) => streams.push(stream),
                Err(error) => error!(%error, "Could not share the screen"),
            }
        }
        if streams.is_empty() || request.answer.send(streams).is_err() {
            info!("The program does not want to see the screen anymore");
            self.stop(compositor, |share| share.session == request.session);
        }
        (self.wake)();
    }

    fn share(
        &mut self,
        compositor: &mut Compositor,
        source: &ShareSource,
        request: &ShareRequest,
    ) -> io::Result<ChosenStream> {
        let is_gone = || io::Error::new(io::ErrorKind::NotFound, "the screen or window is gone");
        let size_px = compositor.share_size_px(source).ok_or_else(is_gone)?;
        let area = match source {
            ShareSource::Screen(name) => {
                let screens = compositor.screens();
                screens
                    .iter()
                    .find(|screen| screen.name == *name)
                    .map(|screen| screen.area)
            }
            ShareSource::Window(id) => compositor.window(*id).map(|managed| compositor.place_of(managed)),
        };
        let area = area.ok_or_else(is_gone)?;
        self.last_number += 1;
        let number = self.last_number;
        let (events, wake) = (self.sender.clone(), self.wake.clone());
        let new = stream::start(size_px, self.wake.clone(), move || {
            if events.send(SharingEvent::StreamEnded(number)).is_ok() {
                wake();
            }
        })?;
        let id = compositor.share(source.clone(), request.wish.shows_pointer, Box::new(new.frames));
        self.active.push(ActiveShare {
            session: request.session.clone(),
            number,
            id,
            _stream: new.stream,
        });
        let is_window = matches!(source, ShareSource::Window(_));
        Ok(ChosenStream {
            node: new.node,
            is_window,
            position: (!is_window).then_some((area.loc.x, area.loc.y)),
            size: (area.size.w, area.size.h),
        })
    }

    pub fn paint(
        &mut self,
        screen: Size,
        hovered: Option<Target>,
        shade: &Texture,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        if let Some(question) = &self.question {
            question
                .chooser
                .paint(&mut self.picture, (screen, hovered), shade, painter, scene);
        }
    }
}
