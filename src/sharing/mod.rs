//! Lets other programs see a screen or window, but only what the user chose and only until the user stops it.

mod access;
mod background;
mod chooser;
mod frames;
mod picture_portal;
mod portal;
pub mod stream;

use std::{
    collections::VecDeque,
    io,
    sync::mpsc::{Receiver, Sender, channel},
};

use rmutter::{Compositor, KeyPress, ShareId, ShareSource, Texture};
use rtk::{Size, apps::AppSystem};
use tracing::{error, info};

use self::{
    access::{AccessQuestion, AccessRequest},
    background::{Background, BackgroundRequest},
    chooser::{Chooser, Content},
    portal::{ChosenStream, PortalLink, Remembered, ShareAnswer, ShareRequest, SharingEvent},
    stream::RunningStream,
};
use crate::{
    dialog_parts::Spoken,
    notifications::Notification,
    painter::{Cached, Painter},
    permission::Wake,
    scene::Scene,
    screenshot::PictureRequest,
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

/// Returns what a screen or window is called in the next session.
fn lasting_name(compositor: &Compositor, source: &ShareSource) -> Option<Remembered> {
    match source {
        ShareSource::Screen(name) => Some(Remembered::Screen(name.clone())),
        ShareSource::Window(id) => compositor.window(*id).map(|managed| Remembered::Window {
            app_id: managed.app_id(),
            title: managed.title(),
        }),
    }
}

/// Finds everything the user shared with the program before, or nothing if a part of it is gone.
fn sources_from_before(compositor: &Compositor, request: &ShareRequest) -> Option<Vec<ShareSource>> {
    let before = &request.wish.before;
    if before.is_empty() {
        return None;
    }
    let choices = chooser::choices(compositor, &request.wish);
    let find = |wanted: &Remembered| {
        let mut sources = choices.iter().map(|choice| &choice.source);
        sources
            .find(|source| lasting_name(compositor, source).as_ref() == Some(wanted))
            .cloned()
    };
    before.iter().map(find).collect()
}

pub struct Sharing {
    events: Receiver<SharingEvent>,
    sender: Sender<SharingEvent>,
    wake: Wake,
    portal_link: PortalLink,
    waiting: VecDeque<ShareRequest>,
    waiting_pictures: VecDeque<PictureRequest>,
    waiting_access: VecDeque<AccessRequest>,
    waiting_background: Vec<BackgroundRequest>,
    pub background: Background,
    question: Option<Question>,
    access: Option<AccessQuestion>,
    access_picture: Cached<access::Content>,
    picture: Cached<Content>,
    active: Vec<ActiveShare>,
    last_number: u64,
}

impl Sharing {
    pub fn start(wake: Wake) -> io::Result<Self> {
        let (sender, events) = channel();
        let background = Background::default();
        let portal_link = portal::start(sender.clone(), wake.clone(), background.states())?;
        Ok(Self {
            events,
            sender,
            wake,
            portal_link,
            waiting: VecDeque::new(),
            waiting_pictures: VecDeque::new(),
            waiting_access: VecDeque::new(),
            waiting_background: Vec::new(),
            background,
            question: None,
            access: None,
            access_picture: Cached::default(),
            picture: Cached::default(),
            active: Vec::new(),
            last_number: 0,
        })
    }

    pub fn is_asking(&self) -> bool {
        self.question.is_some() || self.access.is_some()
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
                SharingEvent::AccessAsked(request) => self.waiting_access.push_back(request),
                SharingEvent::BackgroundAsked(request) => self.waiting_background.push(request),
                SharingEvent::PictureAsked(request) => self.waiting_pictures.push_back(request),
                SharingEvent::SessionClosed(session) => {
                    self.forget(|request| request.session == session);
                    self.stop(compositor, |share| share.session == session);
                }
                SharingEvent::StreamEnded(number) => self.stream_ended(compositor, number),
            }
        }
        self.forget(|request| request.answer.is_canceled());
        self.waiting_access.retain(|request| !request.answer.is_canceled());
        self.access.take_if(|question| question.request.answer.is_canceled());
        let is_new = !self.is_asking() && has_room && self.open_next(compositor, apps);
        if let Some(question) = &mut self.question {
            question
                .chooser
                .update(chooser::choices(compositor, &question.request.wish));
        }
        is_new
    }

    /// Follows the windows of programs and returns messages about programs that run without one.
    pub fn follow_background(&mut self, compositor: &Compositor, apps: &AppSystem) -> Vec<Notification> {
        self.background.follow_windows(compositor, apps, &self.portal_link);
        let requests = self.waiting_background.drain(..);
        requests
            .map(|request| {
                let app = apps.position(&request.app_id).map(|index| &apps.apps()[index]);
                let icon = app.map_or_else(|| request.app_id.clone(), |app| app.icon.clone());
                self.background.ask(request, icon)
            })
            .collect()
    }

    /// Returns the next program that wants a picture or a color, once there is room for a question.
    pub fn next_picture_request(&mut self, has_room: bool) -> Option<PictureRequest> {
        self.waiting_pictures.retain(|request| !request.is_over());
        if !has_room || self.is_asking() {
            return None;
        }
        self.waiting_pictures.pop_front()
    }

    fn open_next(&mut self, compositor: &mut Compositor, apps: &AppSystem) -> bool {
        self.access = self.waiting_access.pop_front().map(AccessQuestion::new);
        if self.access.is_some() {
            return true;
        }
        let next = self.waiting.pop_front();
        let next = next.and_then(|request| match sources_from_before(compositor, &request) {
            Some(sources) => {
                self.share_all(compositor, request, &sources, true);
                None
            }
            None => Some(request),
        });
        self.question = next.map(|request| {
            let asker = chooser::asker_name(&request.app_id, apps);
            Question {
                chooser: Chooser::new(asker, request.wish.takes_many, request.wish.can_be_remembered()),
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
            self.portal_link.close(&session);
        }
    }

    /// Ends everything that programs see and tells them.
    pub fn stop_all(&mut self, compositor: &mut Compositor) {
        let mut sessions: Vec<String> = self.active.iter().map(|share| share.session.clone()).collect();
        sessions.dedup();
        self.stop(compositor, |_| true);
        for session in sessions {
            self.portal_link.close(&session);
        }
    }

    pub fn cancel(&mut self) {
        // The program hears of it because its request is dropped.
        self.question = None;
        self.access = None;
        // The next request may wait already.
        (self.wake)();
    }

    pub fn choose(&mut self, number: usize) {
        if let Some(question) = &mut self.question {
            question.chooser.choose(number);
        }
    }

    pub fn toggle_memory(&mut self) {
        if let Some(question) = &mut self.question {
            question.chooser.toggle_memory();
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

    /// Does what the open question is about, once it can be answered.
    pub fn confirm(&mut self, compositor: &mut Compositor) {
        if let Some(question) = self.access.take_if(|question| question.is_noticed()) {
            // A program that no longer waits needs no permission.
            question.request.answer.send(true).unwrap_or_default();
            (self.wake)();
        }
        self.share_chosen(compositor);
    }

    /// Shares what the user chose, unless nothing is chosen yet.
    fn share_chosen(&mut self, compositor: &mut Compositor) {
        let has_choice = |question: &mut Question| !question.chooser.selected().is_empty();
        let Some(question) = self.question.take_if(has_choice) else {
            return;
        };
        let is_remembered = question.chooser.is_remembered();
        self.share_all(compositor, question.request, question.chooser.selected(), is_remembered);
    }

    fn share_all(
        &mut self,
        compositor: &mut Compositor,
        request: ShareRequest,
        sources: &[ShareSource],
        is_remembered: bool,
    ) {
        let kept = sources.iter().filter(|_| is_remembered);
        let remembered = kept.filter_map(|source| lasting_name(compositor, source)).collect();
        let mut streams = Vec::new();
        for source in sources {
            match self.share(compositor, source, &request) {
                Ok(stream) => streams.push(stream),
                Err(error) => error!(%error, "Could not share the screen"),
            }
        }
        if streams.is_empty() || request.answer.send(ShareAnswer { streams, remembered }).is_err() {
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

    /// Returns what the open question says.
    pub fn spoken(&self) -> Option<Spoken> {
        let access = self.access.as_ref().map(AccessQuestion::spoken);
        access.or_else(|| Some(self.question.as_ref()?.chooser.spoken()))
    }

    /// Returns the name of something that can be shared and whether it is chosen.
    pub fn spoken_choice(&self, number: usize) -> Option<(&str, bool)> {
        self.question.as_ref()?.chooser.spoken_choice(number)
    }

    pub fn is_remembered(&self) -> bool {
        self.question
            .as_ref()
            .is_some_and(|question| question.chooser.is_remembered())
    }

    pub fn paint(
        &mut self,
        screen: Size,
        hovered: Option<Target>,
        shade: &Texture,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        if let Some(question) = &self.access {
            question.paint(&mut self.access_picture, (screen, hovered), shade, painter, scene);
        }
        if let Some(question) = &self.question {
            question
                .chooser
                .paint(&mut self.picture, (screen, hovered), shade, painter, scene);
        }
    }
}
