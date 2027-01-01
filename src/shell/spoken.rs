//! Says what is on the desktop to people who cannot see it.

use std::hash::{DefaultHasher, Hash, Hasher};

use jiff::ZonedDateTime;
use rmutter::{Compositor, Shell, WindowId};
use rtk::{
    Rect,
    reader::{Part, PartKind, Reader, ReaderRequest},
};

use super::{Menu, RunomeShell};
use crate::{
    dialog_parts::Spoken,
    entry_dialog::EntryDialog,
    panel::clock_text,
    stuck_dialog::StuckDialog,
    system_menu::slider_name,
    targets::{SliderKind, SubMenu, Target},
};

const TITLE: &str = "Desktop";

/// What a part of the desktop is and says.
struct Words {
    kind: PartKind,
    name: String,
    detail: String,
}

impl Words {
    fn new(kind: PartKind, name: impl Into<String>) -> Self {
        Self {
            kind,
            name: name.into(),
            detail: String::new(),
        }
    }

    fn button(name: impl Into<String>) -> Self {
        Self::new(PartKind::Button, name)
    }

    fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = detail.into();
        self
    }

    fn part(self, id: u64, place: Rect) -> Part {
        Part {
            id,
            kind: self.kind,
            name: self.name,
            detail: self.detail,
            place,
        }
    }
}

fn list_name(list: SubMenu) -> &'static str {
    match list {
        SubMenu::Leave => "Power Off Menu",
        SubMenu::Speaker => "Sound Outputs",
        SubMenu::Wireless => "Wi-Fi Networks",
        SubMenu::Bluetooth => "Bluetooth Devices",
        SubMenu::Tunnels => "VPNs",
        SubMenu::PowerMode => "Power Modes",
    }
}

/// Returns the number of a part, which stays the same as long as the part exists.
fn number(part: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    part.hash(&mut hasher);
    hasher.finish()
}

fn number_of(target: Target) -> u64 {
    number(format!("{target:?}"))
}

fn heading(text: &str, place: Rect) -> Part {
    Words::new(PartKind::Heading, text).part(number(("heading", text)), place)
}

/// Returns the parts of a question in the order they are read.
fn question_parts(question: &Spoken, place: Rect) -> Vec<Part> {
    let title = Words::new(PartKind::Dialog, &question.title).with_detail(&question.body);
    let mut parts = vec![title.part(number("question"), place)];
    if let Some(field) = &question.field {
        parts.push(Words::new(field.kind(), &field.name).part(number("answer"), place));
    }
    if !question.note.is_empty() {
        parts.push(Words::new(PartKind::Message, &question.note).part(number("note"), place));
    }
    parts
}

impl RunomeShell {
    pub(super) fn start_reader(&mut self, compositor: &Compositor) {
        let waker = compositor.waker();
        self.reader = Some(Reader::new(move || waker.wake()));
    }

    /// Does what the user asked for through a screen reader, which can only use what is in reach.
    pub(super) fn follow_reader(&mut self, compositor: &mut Compositor) {
        let requests = self.reader.as_mut().map(Reader::take_requests).unwrap_or_default();
        // Nothing on the desktop may be used while it is locked.
        if self.lock_screen.is_some() {
            return;
        }
        for request in requests {
            let (ReaderRequest::Use(id) | ReaderRequest::Focus(id) | ReaderRequest::SetValue(id, _)) = request;
            let Some(target) = self
                .reachable()
                .map(|(_, target)| target)
                .find(|at| number_of(*at) == id)
            else {
                continue;
            };
            match request {
                ReaderRequest::Use(_) => self.clicked(compositor, target),
                ReaderRequest::Focus(_) => self.go_to(Some(target)),
                ReaderRequest::SetValue(_, level) => {
                    if let Target::Slider(slider) = target {
                        self.set_slider(slider, level.clamp(0.0, 1.0));
                    }
                }
            }
        }
    }

    /// Returns the parts that nothing else covers, front to back.
    fn reachable(&self) -> impl Iterator<Item = (Rect, Target)> {
        let parts = self.targets.all().iter().copied();
        parts.filter(|(rect, target)| self.targets.at(rect.center()) == Some(*target))
    }

    /// Tells a screen reader what is on the desktop now.
    pub(super) fn tell_reader(&mut self, compositor: &Compositor) {
        if !self.reader.as_ref().is_some_and(Reader::is_active) {
            return;
        }
        let has_focus = self.lock_screen.is_some() || self.has_keyboard();
        let (parts, focus) = self.spoken_parts(compositor);
        if let Some(reader) = &mut self.reader {
            reader.tell(TITLE, parts, focus);
            reader.set_window_focus(has_focus);
        }
    }

    /// Returns what is on the desktop and the part that has the keyboard.
    fn spoken_parts(&self, compositor: &Compositor) -> (Vec<Part>, Option<u64>) {
        let whole = Rect::from_size(self.screen);
        let mut parts = Vec::new();
        if let Some(text) = self.level_popup.spoken(self.painted_at) {
            parts.push(Words::new(PartKind::Message, text).part(number("popup"), whole));
        }
        if let Some(lock_screen) = &self.lock_screen {
            parts.extend(question_parts(&lock_screen.spoken(compositor.is_caps_lock_on()), whole));
            return (parts, lock_screen.is_asking().then(|| number("answer")));
        }
        if let Some((banner, _)) = self.tray.banner(self.painted_at) {
            let words = Words::new(PartKind::Message, &banner.title).with_detail(&banner.body);
            parts.push(words.part(number(("banner", banner.id)), whole));
        }
        if let Some(hint) = self.screenshots.spoken() {
            parts.push(Words::new(PartKind::Message, hint).part(number("screenshot"), whole));
        }
        if let Some(chosen) = self.switcher.selected() {
            let id = number("switcher");
            let title = Words::new(PartKind::Menu, "Switcher").part(number("switcher list"), whole);
            parts.extend([
                title,
                Words::new(PartKind::ListItem(true), &chosen.name).part(id, whole),
            ]);
            return (parts, Some(id));
        }
        let question = self.question(compositor);
        if let Some(question) = &question {
            parts.extend(question_parts(question, whole));
        } else if self.context_menu.is_some() {
            parts.push(Words::new(PartKind::Menu, "Menu").part(number("menu"), whole));
        } else if let Some(menu) = self.menu {
            let name = match menu {
                Menu::Calendar => "Calendar and Messages",
                Menu::System => "Quick Settings",
            };
            parts.push(Words::new(PartKind::Dialog, name).part(number("menu"), whole));
        } else if self.overview.is_open() {
            parts.push(heading("Overview", whole));
        }
        let belongs = |target: &Target| self.belongs_to_open_menu(*target);
        let mut found: Vec<(Rect, Target)> = self.reachable().filter(|(_, target)| belongs(target)).collect();
        found.sort_by_key(|(rect, _)| (rect.y.round() as i32, rect.x.round() as i32));
        let spoken = found.into_iter().filter_map(|(rect, target)| {
            let words = self.words(compositor, question.as_ref(), target)?;
            Some(words.part(number_of(target), rect))
        });
        parts.extend(spoken);
        let field = question.as_ref().and_then(|question| question.field.as_ref());
        (parts, self.spoken_focus(field.is_some()))
    }

    /// Returns whether a part is in the open menu, or anywhere when no menu is open.
    fn belongs_to_open_menu(&self, target: Target) -> bool {
        if self.has_dialog() {
            true
        } else if self.context_menu.is_some() {
            matches!(target, Target::MenuEntry(_))
        } else {
            self.menu.is_none() || target.is_in_menu() && !target.is_on_panel()
        }
    }

    /// Returns the part that keys go to now.
    fn spoken_focus(&self, has_field: bool) -> Option<u64> {
        let menu_entry = self.context_menu.as_ref().and_then(|menu| menu.selected());
        let result = self.overview.marked_result(&self.apps, self.search.as_ref());
        let target = menu_entry
            .map(Target::MenuEntry)
            .or(result)
            .or(self.shortcuts.key_target);
        let typed = has_field.then(|| number("answer"));
        let search = self.overview.is_open().then_some(Target::Search);
        target.map(number_of).or(typed).or(search.map(number_of))
    }

    /// Returns the question that waits for an answer.
    fn question(&self, compositor: &Compositor) -> Option<Spoken> {
        let is_caps_lock_on = compositor.is_caps_lock_on();
        let permission = || self.permissions.as_ref()?.spoken(self.painter.look, is_caps_lock_on);
        self.dialog
            .as_ref()
            .map(|dialog| dialog.spoken())
            .or_else(|| self.entry_dialog.as_ref().map(EntryDialog::spoken))
            .or_else(|| self.stuck_dialog.as_ref().map(StuckDialog::spoken))
            .or_else(permission)
            .or_else(|| self.sharing.as_ref()?.spoken())
    }

    fn app_name(&self, app: usize) -> String {
        self.apps
            .apps()
            .get(app)
            .map(|app| app.name.clone())
            .unwrap_or_default()
    }

    fn window_title(&self, compositor: &Compositor, id: WindowId) -> String {
        compositor.window(id).map(|window| window.title()).unwrap_or_default()
    }

    /// Returns what a part of the desktop says, or nothing for parts that are only a surface.
    fn words(&self, compositor: &Compositor, question: Option<&Spoken>, target: Target) -> Option<Words> {
        if let Some(words) = self.menu_words(target) {
            return Some(words);
        }
        Some(match target {
            Target::Activities => Words::button("Activities"),
            Target::Clock => Words::button(self.spoken_clock()),
            Target::SystemMenu => Words::button("Quick Settings").with_detail(self.spoken_battery()),
            Target::StopSharing => Words::button("Stop Sharing the Screen"),
            Target::StopRecording => Words::button("Finish the Video"),
            Target::ScreenKeyboard => Words::new(PartKind::Toggle(self.keyboard.is_open()), "Screen Keyboard"),
            Target::KeyboardLayout => {
                Words::button("Keyboard Layout").with_detail(self.layout_letters().unwrap_or_default())
            }
            Target::DialogCancel => Words::button(&question?.cancel),
            Target::DialogConfirm => Words::button(&question?.confirm),
            Target::ShareChoice(number) => {
                let (name, is_chosen) = self.sharing.as_ref()?.spoken_choice(number)?;
                Words::new(PartKind::Choice(is_chosen), name)
            }
            Target::ShareMemory => {
                let is_on = self.sharing.as_ref()?.is_remembered();
                Words::new(PartKind::Switch(is_on), "Remember This Choice")
            }
            Target::Search => {
                let query = &self.overview.query;
                Words::new(Spoken::text_field("Search", query).kind(), "Search")
            }
            Target::Window(id) => Words::button(self.window_title(compositor, id)).with_detail("Window"),
            Target::CloseWindow(id) => Words::button(format!("Close {}", self.window_title(compositor, id))),
            Target::Workspace(index) => {
                let is_active = compositor.workspaces().active() == index;
                Words::new(PartKind::Tab(is_active), format!("Workspace {}", index + 1))
            }
            Target::DashApp(app) => {
                let is_running = self.last_window(compositor, app).is_some();
                Words::button(self.app_name(app)).with_detail(if is_running { "Running" } else { "" })
            }
            Target::ShowApps => Words::new(PartKind::Toggle(self.overview.is_grid_open()), "Show Apps"),
            Target::App(app) => Words::button(self.app_name(app)),
            Target::SearchResult { answer, result } => {
                let found = self.search.as_ref()?.answer(answer)?.results.get(result)?;
                Words::button(&found.title).with_detail(&found.text)
            }
            Target::SearchApp(answer) => {
                let app = self
                    .apps
                    .position(&self.search.as_ref()?.answer(answer)?.provider.app)?;
                Words::button(format!("Show All in {}", self.app_name(app)))
            }
            Target::ClearSearch => Words::button("Clear Search"),
            Target::Folder(folder) => {
                let name = &self.overview.grid.folders().get(folder)?.name;
                Words::button(name).with_detail("Folder")
            }
            Target::FolderName => Words::button("Rename Folder"),
            Target::GridPage(page) | Target::FolderPage(page) => Words::button(format!("Page {}", page + 1)),
            Target::MenuEntry(row) => {
                let (label, is_checked) = self.context_menu.as_ref()?.label(row)?;
                Words::new(PartKind::MenuItem, label).with_detail(if is_checked { "On" } else { "" })
            }
            _ => return None,
        })
    }

    /// Returns what a part of the menus of the panel says.
    fn menu_words(&self, target: Target) -> Option<Words> {
        let button = match target {
            Target::PreviousMonth => "Previous Month",
            Target::NextMonth => "Next Month",
            Target::Today => "Go to Today",
            Target::AddEvent => "Add Event",
            Target::RemoveEvent(_) => "Remove Event",
            Target::WorldClocks => "World Clocks",
            Target::Weather => "Weather",
            Target::ScreenshotButton => "Take Screenshot",
            Target::BatteryButton => return Some(Words::button(self.spoken_battery())),
            Target::SubMenu(list) => list_name(list),
            Target::CloseSubMenu => "Close List",
            Target::ListRow(row) => {
                let (name, is_chosen) = self.system_menu.row(row)?;
                return Some(Words::new(PartKind::MenuItem, name).with_detail(if is_chosen { "On" } else { "" }));
            }
            Target::LockButton => "Lock",
            Target::SettingsButton => "Settings",
            Target::ClearNotifications => "Clear All Messages",
            Target::Notification(id) => {
                let message = self.tray.find(id)?;
                return Some(Words::button(&message.title).with_detail(&message.body));
            }
            Target::CloseNotification(id) => {
                return Some(Words::button(format!("Dismiss {}", self.tray.find(id)?.title)));
            }
            Target::ExpandNotification(id) => {
                return Some(Words::button(if self.cards.is_open(id) {
                    "Show Less"
                } else {
                    "Show More"
                }));
            }
            Target::NotificationAction { id, index } => {
                return Some(Words::button(&self.tray.find(id)?.buttons().nth(index)?.label));
            }
            Target::MuteSpeaker | Target::Slider(_) => return self.slider_words(target),
            _ => return self.tile_words(target),
        };
        Some(Words::button(button))
    }

    fn slider_words(&self, target: Target) -> Option<Words> {
        let sliders = self.system_content().sliders;
        let level_of = |kind: SliderKind| {
            sliders
                .iter()
                .find(|slider| slider.kind == kind)
                .map(|slider| slider.level)
        };
        Some(match target {
            Target::Slider(kind) => Words::new(PartKind::Slider(level_of(kind)?), slider_name(kind)),
            _ => Words::new(PartKind::Toggle(level_of(SliderKind::Volume)? <= 0.0), "Mute"),
        })
    }

    fn tile_words(&self, target: Target) -> Option<Words> {
        let tiles = self.system_content().tiles;
        let tile = tiles.into_iter().find(|tile| tile.target == target)?;
        let words = Words::new(PartKind::Toggle(tile.is_on), tile.name);
        Some(words.with_detail(tile.detail.unwrap_or_default()))
    }

    fn spoken_clock(&self) -> String {
        clock_text(&ZonedDateTime::now(), self.clock_style)
    }

    fn spoken_battery(&self) -> String {
        let battery = self.status.battery;
        battery
            .map(|battery| format!("Battery {} percent", battery.percent))
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{dialog_parts::SpokenField, prompt::Entered};

    fn question(entered: Entered, note: &str) -> Spoken {
        Spoken {
            field: Some(SpokenField {
                name: "Password".to_owned(),
                entered,
            }),
            note: note.to_owned(),
            ..Spoken::new("Password Required", "To change the clock".to_owned(), "Allow")
        }
    }

    #[test]
    fn a_question_is_read_with_its_text_field_and_what_went_wrong() {
        let parts = question_parts(&question(Entered::Dots(3), "Try again"), Rect::default());
        let names: Vec<&str> = parts.iter().map(|part| part.name.as_str()).collect();
        assert_eq!(names, ["Password Required", "Password", "Try again"]);
        assert_eq!(parts[0].detail, "To change the clock");
        assert_eq!(parts[2].kind, PartKind::Message);
    }

    #[test]
    fn a_secret_is_only_dots() {
        let parts = question_parts(&question(Entered::Dots(3), ""), Rect::default());
        assert_eq!(parts.len(), 2);
        assert!(matches!(&parts[1].kind, PartKind::SecretField(text) if text.lines == ["•••"]));
        let parts = question_parts(&question(Entered::Text("ls".to_owned()), ""), Rect::default());
        assert!(matches!(&parts[1].kind, PartKind::Field(text) if text.lines == ["ls"]));
    }

    #[test]
    fn every_part_has_its_own_number() {
        assert_eq!(number_of(Target::App(1)), number_of(Target::App(1)));
        assert_ne!(number_of(Target::App(1)), number_of(Target::App(2)));
        assert_ne!(number_of(Target::App(1)), number_of(Target::DashApp(1)));
    }
}
