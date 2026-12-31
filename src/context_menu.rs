//! The menu of a right click on an application, a window or the free desktop.

use rmutter::{Compositor, Direction, Keysym, ManagedWindow, Placement, Texture, WindowId};
use rtk::{Point, Rect, Size, TextStyle, Weight, apps::AppSystem};

use crate::{
    dash::Edge,
    painter::{Cached, Look, Painter, SMALL_TEXT_SIZE, TEXT_SIZE},
    scene::Scene,
    targets::{SettingsPage, Target},
};

const PADDING: f32 = 6.0;
const RADIUS: f32 = 14.0;
const ROW_HEIGHT: f32 = 32.0;
const ROW_RADIUS: f32 = 8.0;
const LINE_HEIGHT: f32 = 11.0;
const TEXT_MARGIN: f32 = 12.0;
const MARK_SIZE: f32 = 16.0;
const MIN_WIDTH: f32 = 180.0;
const MAX_WIDTH: f32 = 340.0;
/// Free space between the menu and the edges of the screen.
const SCREEN_MARGIN: f32 = 6.0;
/// The most windows of one application that are listed.
const MAX_WINDOWS: usize = 10;

/// What an entry does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuCommand {
    ShowWindow(WindowId),
    /// Starts an application again.
    NewWindow(usize),
    /// Something the application offers itself, counted from the first.
    AppAction {
        app: usize,
        index: usize,
    },
    Pin(usize),
    Unpin(usize),
    /// Closes every window of an application.
    Quit(usize),
    TakePicture(WindowId),
    Minimize(WindowId),
    Place(WindowId, Placement),
    Move(WindowId),
    Resize(WindowId),
    SetAbove(WindowId, bool),
    SetOnAllWorkspaces(WindowId, bool),
    MoveToWorkspace(WindowId, usize),
    MoveToScreen(WindowId, Direction),
    Close(WindowId),
    OpenSettings,
    OpenSettingsPage(SettingsPage),
    OpenTerminal,
    OpenFolder(usize),
    RenameFolder(usize),
    /// Gives the applications of a folder their own places again.
    DissolveFolder(usize),
    LeaveFolder(usize),
}

const SCREEN_LABELS: [(&str, Direction); 4] = [
    ("Move to Monitor Up", Direction::Up),
    ("Move to Monitor Down", Direction::Down),
    ("Move to Monitor Left", Direction::Left),
    ("Move to Monitor Right", Direction::Right),
];

#[derive(Clone, Debug, PartialEq)]
enum Row {
    Line,
    Heading(String),
    Entry {
        label: String,
        command: MenuCommand,
        is_checked: bool,
    },
}

impl Row {
    fn entry(label: impl Into<String>, command: MenuCommand) -> Self {
        Self::Entry {
            label: label.into(),
            command,
            is_checked: false,
        }
    }

    fn height(&self) -> f32 {
        match self {
            Row::Line => LINE_HEIGHT,
            Row::Heading(_) | Row::Entry { .. } => ROW_HEIGHT,
        }
    }
}

/// How far a menu moves while it opens.
const MENU_RISE: f32 = 6.0;
/// Where a menu below something comes from.
pub const MENU_ORIGIN: Point = Point::new(0.0, -MENU_RISE);

/// Where a menu opens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Anchor {
    Pointer(Point),
    /// Next to a tile of the dash on one side of the screen.
    Beside(Rect, Edge),
}

pub struct ContextMenu {
    rows: Vec<Row>,
    anchor: Anchor,
    /// The entry the keyboard is at.
    selected: Option<usize>,
    size: Option<Size>,
    picture: Cached<(Look, Option<usize>)>,
}

/// Joins groups of rows with lines between them.
fn joined(groups: impl IntoIterator<Item = Vec<Row>>) -> Vec<Row> {
    let mut rows = Vec::new();
    for group in groups.into_iter().filter(|group| !group.is_empty()) {
        if !rows.is_empty() {
            rows.push(Row::Line);
        }
        rows.extend(group);
    }
    rows
}

/// Moves a length so that it stays between two edges.
fn kept_between(start: f32, length: f32, room: f32) -> f32 {
    let last = (room - length - SCREEN_MARGIN).max(SCREEN_MARGIN);
    start.clamp(SCREEN_MARGIN, last).round()
}

/// Returns where a menu goes so that it is on the screen and does not cover what it belongs to.
fn place(anchor: Anchor, size: Size, screen: Rect) -> Rect {
    const GAP: f32 = 8.0;
    let anchor = anchor.translated(-screen.x, -screen.y);
    let (x, y) = match anchor {
        Anchor::Pointer(at) => {
            let is_low = at.y + size.height + SCREEN_MARGIN > screen.height;
            let is_far_right = at.x + size.width + SCREEN_MARGIN > screen.width;
            (
                if is_far_right { at.x - size.width } else { at.x },
                if is_low { at.y - size.height } else { at.y },
            )
        }
        Anchor::Beside(tile, Edge::Left) => (tile.right() + GAP, tile.center().y - size.height / 2.0),
        Anchor::Beside(tile, Edge::Right) => (tile.x - GAP - size.width, tile.center().y - size.height / 2.0),
        Anchor::Beside(tile, Edge::Bottom) => (tile.center().x - size.width / 2.0, tile.y - GAP - size.height),
    };
    Rect::new(
        kept_between(x, size.width, screen.width),
        kept_between(y, size.height, screen.height),
        size.width,
        size.height,
    )
    .translated(screen.x, screen.y)
}

/// Returns the entries that take a window to the workspaces beside its own.
fn workspace_rows(window: &ManagedWindow, count: usize) -> Vec<Row> {
    let own = window.workspace();
    let to = |label: &str, workspace| Row::entry(label, MenuCommand::MoveToWorkspace(window.id(), workspace));
    let left = own
        .checked_sub(1)
        .map(|workspace| to("Move to Workspace Left", workspace));
    let right = (own + 1 < count).then(|| to("Move to Workspace Right", own + 1));
    left.into_iter().chain(right).collect()
}

impl Anchor {
    fn translated(self, x: f32, y: f32) -> Self {
        match self {
            Anchor::Pointer(at) => Anchor::Pointer(Point::new(at.x + x, at.y + y)),
            Anchor::Beside(tile, edge) => Anchor::Beside(tile.translated(x, y), edge),
        }
    }
}

impl ContextMenu {
    fn new(rows: Vec<Row>, anchor: Anchor) -> Self {
        Self {
            rows,
            anchor,
            selected: None,
            size: None,
            picture: Cached::default(),
        }
    }

    /// The menu of an application with its windows and what it offers.
    pub fn for_app(compositor: &Compositor, apps: &AppSystem, app: usize, is_pinned: bool, anchor: Anchor) -> Self {
        let about = &apps.apps()[app];
        let windows: Vec<Row> = compositor
            .windows()
            .filter(|window| apps.of_window(&window.app_id()) == Some(app))
            .take(MAX_WINDOWS)
            .map(|window| {
                let title = window.title();
                let label = if title.is_empty() { about.name.clone() } else { title };
                Row::entry(label, MenuCommand::ShowWindow(window.id()))
            })
            .collect();
        let is_running = !windows.is_empty();
        let heading = is_running.then(|| Row::Heading("Open Windows".to_owned()));
        let own = about
            .actions
            .iter()
            .enumerate()
            .map(|(index, action)| Row::entry(&action.name, MenuCommand::AppAction { app, index }));
        let offers_window = about.actions.iter().any(|action| action.id == "new-window");
        let new_window = (!offers_window).then(|| Row::entry("New Window", MenuCommand::NewWindow(app)));
        let pin = if is_pinned {
            Row::entry("Unpin", MenuCommand::Unpin(app))
        } else {
            Row::entry("Pin to Dock", MenuCommand::Pin(app))
        };
        let quit = is_running.then(|| Row::entry("Quit", MenuCommand::Quit(app)));
        let groups = [
            heading.into_iter().chain(windows).collect(),
            new_window.into_iter().chain(own).collect(),
            vec![pin],
            quit.into_iter().collect(),
        ];
        Self::new(joined(groups), anchor)
    }

    /// The menu of a window, or nothing when the window is gone.
    pub fn for_window(compositor: &Compositor, id: WindowId, position: Point) -> Option<Self> {
        let window = compositor.window(id)?;
        let mut rows = vec![
            Row::entry("Take Screenshot", MenuCommand::TakePicture(id)),
            Row::entry("Hide", MenuCommand::Minimize(id)),
        ];
        if window.can_resize() {
            let is_floating = window.placement() == Placement::Floating;
            let (label, placement) = if is_floating {
                ("Maximize", Placement::Maximized)
            } else {
                ("Restore", Placement::Floating)
            };
            rows.push(Row::entry(label, MenuCommand::Place(id, placement)));
            rows.push(Row::entry("Move", MenuCommand::Move(id)));
            if is_floating {
                rows.push(Row::entry("Resize", MenuCommand::Resize(id)));
            }
        } else {
            rows.push(Row::entry("Move", MenuCommand::Move(id)));
        }
        let is_everywhere = window.is_on_all_workspaces();
        rows.push(Row::Entry {
            label: "Always on Top".to_owned(),
            command: MenuCommand::SetAbove(id, !window.is_above()),
            is_checked: window.is_above(),
        });
        rows.push(Row::Entry {
            label: "Always on Visible Workspace".to_owned(),
            command: MenuCommand::SetOnAllWorkspaces(id, !is_everywhere),
            is_checked: is_everywhere,
        });
        if !is_everywhere {
            rows.extend(workspace_rows(window, compositor.workspaces().count()));
        }
        let screens = SCREEN_LABELS
            .iter()
            .filter(|(_, direction)| compositor.has_screen_beside(window, *direction));
        rows.extend(screens.map(|(label, direction)| Row::entry(*label, MenuCommand::MoveToScreen(id, *direction))));
        let groups = [rows, vec![Row::entry("Close", MenuCommand::Close(id))]];
        Some(Self::new(joined(groups), Anchor::Pointer(position)))
    }

    /// Starts at the first entry, for a menu that was opened with the keyboard.
    pub fn at_first(mut self) -> Self {
        self.selected = (0..self.rows.len()).find(|row| self.command(*row).is_some());
        self
    }

    /// The menu of the free desktop.
    pub fn for_desktop(position: Point) -> Self {
        let page = |label: &str, page| Row::entry(label, MenuCommand::OpenSettingsPage(page));
        let groups = [
            vec![page("Change Background…", SettingsPage::Appearance)],
            vec![Row::entry("Open Terminal", MenuCommand::OpenTerminal)],
            vec![
                page("Display Settings", SettingsPage::Displays),
                Row::entry("Settings", MenuCommand::OpenSettings),
            ],
        ];
        Self::new(joined(groups), Anchor::Pointer(position))
    }

    /// The menu of a folder in the grid.
    pub fn for_folder(folder: usize, position: Point) -> Self {
        let groups = [
            vec![
                Row::entry("Open", MenuCommand::OpenFolder(folder)),
                Row::entry("Rename…", MenuCommand::RenameFolder(folder)),
            ],
            vec![Row::entry("Remove Folder", MenuCommand::DissolveFolder(folder))],
        ];
        Self::new(joined(groups), Anchor::Pointer(position))
    }

    /// Adds the way out of a folder to the menu of an application.
    pub fn with_way_out(mut self, app: usize) -> Self {
        self.rows.push(Row::Line);
        self.rows
            .push(Row::entry("Remove from Folder", MenuCommand::LeaveFolder(app)));
        self
    }

    /// The menu of the dock itself.
    pub fn for_dock(anchor: Anchor) -> Self {
        let settings = MenuCommand::OpenSettingsPage(SettingsPage::Dock);
        Self::new(vec![Row::entry("Dock Settings", settings)], anchor)
    }

    pub fn command(&self, row: usize) -> Option<MenuCommand> {
        match self.rows.get(row)? {
            Row::Entry { command, .. } => Some(*command),
            Row::Line | Row::Heading(_) => None,
        }
    }

    /// Returns what an entry says and whether it is checked.
    pub fn label(&self, row: usize) -> Option<(&str, bool)> {
        match self.rows.get(row)? {
            Row::Entry { label, is_checked, .. } => Some((label, *is_checked)),
            Row::Line | Row::Heading(_) => None,
        }
    }

    /// Returns the entry the keyboard is at.
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// Goes through the entries and returns the one that was chosen.
    pub fn key(&mut self, key: Keysym) -> Option<MenuCommand> {
        let entries: Vec<usize> = (0..self.rows.len())
            .filter(|row| self.command(*row).is_some())
            .collect();
        let place = self
            .selected
            .and_then(|row| entries.iter().position(|entry| *entry == row));
        let last = entries.len() - 1;
        match key {
            Keysym::Return | Keysym::KP_Enter | Keysym::space => return self.command(self.selected?),
            Keysym::Down => {
                let next = place.map_or(0, |place| if place == last { 0 } else { place + 1 });
                self.selected = Some(entries[next]);
            }
            Keysym::Up => {
                let next = place.filter(|place| *place > 0).map_or(last, |place| place - 1);
                self.selected = Some(entries[next]);
            }
            _ => {}
        }
        None
    }

    fn measure(&self, painter: &mut Painter) -> Size {
        let height: f32 = self.rows.iter().map(Row::height).sum();
        let style = TextStyle::new(TEXT_SIZE, painter.palette().text);
        let widest = self
            .rows
            .iter()
            .map(|row| match row {
                Row::Line => 0.0,
                Row::Heading(text) => painter.text.measure(text, style).width,
                Row::Entry { label, .. } => painter.text.measure(label, style).width,
            })
            .fold(0.0, f32::max);
        let has_marks = self
            .rows
            .iter()
            .any(|row| matches!(row, Row::Entry { is_checked: true, .. }));
        let marks = if has_marks { MARK_SIZE + TEXT_MARGIN } else { 0.0 };
        let width = widest + (TEXT_MARGIN + PADDING) * 2.0 + marks;
        Size::new(width.clamp(MIN_WIDTH, MAX_WIDTH).ceil(), height + PADDING * 2.0)
    }

    /// Returns where the rows are, counted from the corner of the menu.
    fn row_places(&self, width: f32) -> Vec<Rect> {
        let mut y = PADDING;
        self.rows
            .iter()
            .map(|row| {
                let rect = Rect::new(PADDING, y, width - PADDING * 2.0, row.height());
                y += row.height();
                rect
            })
            .collect()
    }

    /// Returns whether the menu belongs to a screen.
    pub fn anchor(&self) -> Anchor {
        self.anchor
    }

    /// Returns where the menu comes from when it opens, seen from its place.
    pub fn origin(&self) -> Point {
        match self.anchor {
            Anchor::Pointer(_) => MENU_ORIGIN,
            Anchor::Beside(_, Edge::Left) => Point::new(-MENU_RISE, 0.0),
            Anchor::Beside(_, Edge::Right) => Point::new(MENU_RISE, 0.0),
            Anchor::Beside(_, Edge::Bottom) => Point::new(0.0, MENU_RISE),
        }
    }

    pub fn is_on(&self, screen: Rect) -> bool {
        screen.contains(match self.anchor {
            Anchor::Pointer(at) => at,
            Anchor::Beside(tile, _) => tile.center(),
        })
    }

    pub fn paint(&mut self, screen: Rect, hovered: Option<Target>, painter: &mut Painter, scene: &mut Scene) {
        let size = match self.size {
            Some(size) => size,
            None => *self.size.insert(self.measure(painter)),
        };
        // The pointer takes over from the keyboard.
        if let Some(Target::MenuEntry(row)) = hovered {
            self.selected = Some(row);
        }
        let place = place(self.anchor, size, screen);
        let rows = self.row_places(size.width);
        let texture = self.picture.get((painter.look, self.selected), |(_, selected)| {
            draw(&self.rows, &rows, *selected, size, painter)
        });
        scene.picture(&texture, place, 1.0);
        for (index, rect) in rows.iter().enumerate() {
            let target = if self.command(index).is_some() {
                Target::MenuEntry(index)
            } else {
                Target::Surface
            };
            scene.target(rect.translated(place.x, place.y), target);
        }
        scene.target(place, Target::Surface);
    }
}

fn draw(rows: &[Row], places: &[Rect], selected: Option<usize>, size: Size, painter: &mut Painter) -> Texture {
    let palette = painter.palette();
    let mut canvas = painter.popover(size, RADIUS);
    for (index, (row, place)) in rows.iter().zip(places).enumerate() {
        let text_place = Rect::new(
            place.x + TEXT_MARGIN,
            place.y,
            place.width - TEXT_MARGIN * 2.0,
            place.height,
        );
        match row {
            Row::Line => {
                let line = Rect::new(place.x, place.center().y.floor(), place.width, 1.0);
                canvas.fill(line, palette.popover_border);
            }
            Row::Heading(text) => {
                let style = TextStyle::new(SMALL_TEXT_SIZE, palette.dim_text).weight(Weight::Bold);
                painter.text.draw(&mut canvas, text, text_place, style);
            }
            Row::Entry { label, is_checked, .. } => {
                if selected == Some(index) {
                    canvas.fill_rounded(*place, ROW_RADIUS, palette.control_hover);
                }
                let style = TextStyle::new(TEXT_SIZE, palette.text);
                painter.text.draw(&mut canvas, label, text_place, style);
                if *is_checked {
                    let x = text_place.right() - MARK_SIZE;
                    let mark = Rect::new(x, place.center().y - MARK_SIZE / 2.0, MARK_SIZE, MARK_SIZE);
                    painter.symbol(&mut canvas, "object-select-symbolic", mark, palette.accent);
                }
            }
        }
    }
    Texture::new(&canvas)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect::new(0.0, 0.0, 1000.0, 800.0);
    const MENU: Size = Size::new(200.0, 150.0);

    #[test]
    fn menus_open_away_from_the_edges_of_the_screen() {
        let at = |x: f32, y: f32| place(Anchor::Pointer(Point::new(x, y)), MENU, SCREEN);
        assert_eq!(at(100.0, 100.0), Rect::new(100.0, 100.0, 200.0, 150.0));
        assert_eq!(at(950.0, 780.0), Rect::new(750.0, 630.0, 200.0, 150.0));
    }

    #[test]
    fn a_menu_never_covers_its_tile() {
        let tiles = [
            (Rect::new(0.0, 40.0, 60.0, 60.0), Edge::Left),
            (Rect::new(940.0, 700.0, 60.0, 60.0), Edge::Right),
            (Rect::new(0.0, 740.0, 60.0, 60.0), Edge::Bottom),
        ];
        for (tile, edge) in tiles {
            let menu = place(Anchor::Beside(tile, edge), MENU, SCREEN);
            let is_apart = menu.x >= tile.right() || menu.right() <= tile.x || menu.bottom() <= tile.y;
            assert!(is_apart, "{edge:?} {menu:?}");
            assert!(menu.x >= 0.0 && menu.y >= 0.0 && menu.right() <= 1000.0 && menu.bottom() <= 800.0);
        }
    }

    #[test]
    fn the_keyboard_skips_lines_and_goes_around() {
        let mut menu = ContextMenu::for_desktop(Point::default());
        assert_eq!(menu.key(Keysym::Return), None);
        menu.key(Keysym::Down);
        let first = menu.key(Keysym::Return);
        assert_eq!(first, Some(MenuCommand::OpenSettingsPage(SettingsPage::Appearance)));
        menu.key(Keysym::Up);
        assert_eq!(menu.key(Keysym::Return), Some(MenuCommand::OpenSettings));
        menu.key(Keysym::Up);
        menu.key(Keysym::Up);
        assert_eq!(menu.key(Keysym::Return), Some(MenuCommand::OpenTerminal));
    }
}
