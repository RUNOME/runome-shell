//! The applications in the overview, with their folders and what the user drags.

mod folders;

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use rlibadwaita::{Animation, Easing};
use rmutter::Texture;
use rtk::{Align, Point, Rect, Size, TextStyle, Weight, apps::AppSystem};
use runome_settings_daemon::AppFolder;

use folders::members;
pub use folders::{GridItem, items, put, take_out};

use crate::{
    dialog_parts::SHADE_OPACITY,
    layout::Grid,
    painter::{Cached, Look, Painter, TEXT_SIZE},
    scene::Scene,
    targets::Target,
};

const TURN_DURATION: Duration = Duration::from_millis(250);
/// How far the applications move while they appear.
const GRID_SLIDE: f32 = 88.0;
pub const APP_TILE: Size = Size::new(124.0, 128.0);
const DOTS_HEIGHT: f32 = 24.0;
const DRAGGED_SIZE: f32 = 80.0;
/// How well the place that a dragged application comes from is seen.
const LEFT_BEHIND_OPACITY: f32 = 0.3;
const FOLDER_SIZE: Size = Size::new(664.0, 520.0);
const FOLDER_RADIUS: f32 = 28.0;
const FOLDER_HEADER_HEIGHT: f32 = 64.0;
const FOLDER_MARGIN: f32 = 24.0;
/// The longest name of a folder in letters.
const MAX_NAME_LETTERS: usize = 60;

/// What the grid needs to know about the rest of the desktop.
#[derive(Clone, Copy)]
pub struct GridContext<'a> {
    pub apps: &'a AppSystem,
    pub hovered: Option<Target>,
    pub now: Instant,
}

/// Something in the grid or the search results.
pub struct Tile {
    pub item: GridItem,
    pub rect: Rect,
    pub opacity: f32,
    pub is_highlighted: bool,
}

/// A name that the user is changing.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct NewName {
    text: String,
    /// Whether the first letter replaces the old name.
    is_untouched: bool,
}

struct OpenFolder {
    index: usize,
    page: Animation,
    new_name: Option<NewName>,
}

/// An application under the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DraggedApp {
    pub app: usize,
    /// Whether it comes from the dash and not from the grid.
    pub is_from_dash: bool,
    pub at: Point,
}

/// Everything that is drawn on an open folder besides its applications.
#[derive(Clone, PartialEq)]
struct FolderLook {
    look: Look,
    size: (u32, u32),
    name: String,
    new_name: Option<NewName>,
    is_name_hovered: bool,
}

pub struct AppGrid {
    folders: Vec<AppFolder>,
    page: Animation,
    open: Option<OpenFolder>,
    pub dragged: Option<DraggedApp>,
    tiles: HashMap<GridItem, Cached<(Look, bool)>>,
    dots: Cached<(Look, usize, usize)>,
    folder_dots: Cached<(Look, usize, usize)>,
    folder_picture: Cached<FolderLook>,
    dragged_picture: Cached<(Look, usize)>,
}

fn turning() -> Animation {
    Animation::resting_at(0.0, TURN_DURATION, Easing::OutCubic)
}

impl AppGrid {
    pub fn new() -> Self {
        Self {
            folders: Vec::new(),
            page: turning(),
            open: None,
            dragged: None,
            tiles: HashMap::new(),
            dots: Cached::default(),
            folder_dots: Cached::default(),
            folder_picture: Cached::default(),
            dragged_picture: Cached::default(),
        }
    }

    pub fn folders(&self) -> &[AppFolder] {
        &self.folders
    }

    pub fn set_folders(&mut self, folders: Vec<AppFolder>) {
        if folders == self.folders {
            return;
        }
        // Another folder may have the number of the open one now.
        let name = self
            .open
            .as_ref()
            .and_then(|open| self.folders.get(open.index))
            .cloned();
        self.folders = folders;
        let is_same = |folder: &AppFolder| {
            let shares_app = |old: &AppFolder| folder.apps.iter().any(|id| old.apps.contains(id));
            name.as_ref().is_some_and(shares_app)
        };
        let index = self.folders.iter().position(is_same);
        self.open = self
            .open
            .take()
            .zip(index)
            .map(|(open, index)| OpenFolder { index, ..open });
        self.tiles.clear();
    }

    /// Draws everything again after applications were installed or removed.
    pub fn forget_apps(&mut self) {
        self.tiles.clear();
        self.dragged = None;
        self.dragged_picture = Cached::default();
    }

    /// Goes back to the state of a closed overview.
    pub fn leave(&mut self) {
        self.open = None;
        self.dragged = None;
    }

    pub fn start_over(&mut self) {
        self.page.jump_to(0.0);
    }

    /// Returns the page in view, counted from zero.
    #[cfg(test)]
    pub fn page(&self) -> usize {
        self.page.target() as usize
    }

    pub fn is_animating(&self, now: Instant) -> bool {
        let is_folder_turning = self.open.as_ref().is_some_and(|open| open.page.is_running(now));
        self.page.is_running(now) || is_folder_turning
    }

    pub fn open_folder(&mut self, index: usize) {
        self.open = Some(OpenFolder {
            index,
            page: turning(),
            new_name: None,
        });
    }

    pub fn is_folder_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn close_folder(&mut self) {
        self.open = None;
    }

    pub fn start_renaming(&mut self) {
        if let Some(open) = &mut self.open {
            open.new_name = self.folders.get(open.index).map(|folder| NewName {
                text: folder.name.clone(),
                is_untouched: true,
            });
        }
    }

    pub fn is_renaming(&self) -> bool {
        self.open.as_ref().is_some_and(|open| open.new_name.is_some())
    }

    pub fn type_name(&mut self, typed: &str) {
        let Some(name) = self.open.as_mut().and_then(|open| open.new_name.as_mut()) else {
            return;
        };
        if std::mem::take(&mut name.is_untouched) {
            name.text.clear();
        }
        let room = MAX_NAME_LETTERS.saturating_sub(name.text.chars().count());
        name.text
            .extend(typed.chars().filter(|letter| !letter.is_control()).take(room));
    }

    pub fn erase_from_name(&mut self) {
        if let Some(name) = self.open.as_mut().and_then(|open| open.new_name.as_mut()) {
            if std::mem::take(&mut name.is_untouched) {
                name.text.clear();
            }
            name.text.pop();
        }
    }

    pub fn cancel_renaming(&mut self) {
        if let Some(open) = &mut self.open {
            open.new_name = None;
        }
    }

    /// Ends renaming and returns the folders with the new name, unless it is empty or the same.
    pub fn finish_renaming(&mut self) -> Option<Vec<AppFolder>> {
        let open = self.open.as_mut()?;
        let name = open.new_name.take()?.text.trim().to_owned();
        let mut folders = self.folders.clone();
        let folder = folders.get_mut(open.index)?;
        if name.is_empty() || name == folder.name {
            return None;
        }
        folder.name = name;
        Some(folders)
    }

    pub fn show_page(&mut self, page: usize) {
        self.page.animate_to(page as f32, Instant::now());
    }

    pub fn show_folder_page(&mut self, page: usize) {
        if let Some(open) = &mut self.open {
            open.page.animate_to(page as f32, Instant::now());
        }
    }

    /// Returns the page in view, which may be between two, and the last page.
    pub fn view(&self, area: Rect, apps: &AppSystem) -> (f32, f32) {
        let count = items(apps, &self.folders).len();
        let last = Grid::new(area, APP_TILE).page_count(count) - 1;
        (self.page.value(Instant::now()), last as f32)
    }

    /// Moves the pages along with fingers.
    pub fn move_to(&mut self, position: f32) {
        self.page.jump_to(position);
    }

    /// Goes to the next or previous page of the open folder, or of the grid.
    pub fn step_page(&mut self, is_forward: bool, (screen, area): (Size, Rect), apps: &AppSystem) {
        let step = |page: &mut Animation, last: usize| {
            let current = page.target() as usize;
            let next = if is_forward {
                (current + 1).min(last)
            } else {
                current.saturating_sub(1)
            };
            page.animate_to(next as f32, Instant::now());
        };
        if let Some(open) = &mut self.open {
            let count = self
                .folders
                .get(open.index)
                .map_or(0, |folder| members(apps, folder).len());
            let grid = Grid::new(folder_grid_area(folder_rect(screen)), APP_TILE);
            step(&mut open.page, grid.page_count(count) - 1);
            return;
        }
        let count = items(apps, &self.folders).len();
        step(&mut self.page, Grid::new(area, APP_TILE).page_count(count) - 1);
    }

    /// Draws an application or a folder, which reacts to the pointer.
    pub fn paint_tile(&mut self, tile: Tile, apps: &AppSystem, painter: &mut Painter, scene: &mut Scene) {
        let folders = &self.folders;
        let key = (painter.look, tile.is_highlighted);
        let texture = self.tiles.entry(tile.item).or_default().get(key, |_| match tile.item {
            GridItem::App(app) => {
                let entry = &apps.apps()[app];
                painter.app_tile(&entry.name, &entry.icon, APP_TILE, tile.is_highlighted)
            }
            GridItem::Folder(index) => {
                let folder = &folders[index];
                let shown = members(apps, folder).into_iter();
                let icons: Vec<&str> = shown.map(|app| apps.apps()[app].icon.as_str()).collect();
                painter.folder_tile(&folder.name, &icons, APP_TILE, tile.is_highlighted)
            }
        });
        let is_dragged = |dragged: &DraggedApp| !dragged.is_from_dash && tile.item == GridItem::App(dragged.app);
        let share = if self.dragged.as_ref().is_some_and(is_dragged) {
            LEFT_BEHIND_OPACITY
        } else {
            1.0
        };
        scene.picture(&texture, tile.rect, tile.opacity * share);
        let target = match tile.item {
            GridItem::App(app) => Target::App(app),
            GridItem::Folder(index) => Target::Folder(index),
        };
        scene.target(tile.rect, target);
    }

    /// Draws the page in view and the ones that move in or out next to it.
    pub fn paint(
        &mut self,
        (screen, area): (Size, Rect),
        opacity: f32,
        context: GridContext,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        let grid = Grid::new(area, APP_TILE);
        let items = items(context.apps, &self.folders);
        let pages = grid.page_count(items.len());
        // Fewer pages are left after applications were put together.
        let last = (pages - 1) as f32;
        if self.page.target() > last {
            self.page.animate_to(last, context.now);
        }
        let current = self.page.target() as usize;
        let center = Point::new(area.center().x, area.bottom() - DOTS_HEIGHT / 2.0);
        let place = (center, opacity);
        paint_dots(
            &mut self.dots,
            (pages, current),
            place,
            Target::GridPage,
            painter,
            scene,
        );
        let scroll = self.page.value(context.now);
        let slide = (1.0 - opacity) * GRID_SLIDE;
        for (place, item) in items.into_iter().enumerate() {
            let offset = (place / grid.page_size()) as f32 - scroll;
            if offset.abs() >= 1.0 {
                continue;
            }
            let rect = grid
                .tile(place % grid.page_size())
                .translated(offset * screen.width, slide);
            let is_hovered = match item {
                GridItem::App(app) => context.hovered == Some(Target::App(app)),
                GridItem::Folder(index) => context.hovered == Some(Target::Folder(index)),
            };
            let tile = Tile {
                item,
                rect,
                opacity,
                is_highlighted: is_hovered,
            };
            self.paint_tile(tile, context.apps, painter, scene);
        }
    }

    /// Draws the open folder over everything else in the overview.
    pub fn paint_folder(
        &mut self,
        screen: Size,
        shade: &Texture,
        context: GridContext,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        let Some(open) = &self.open else {
            return;
        };
        let Some(folder) = self.folders.get(open.index) else {
            return;
        };
        let rect = folder_rect(screen);
        let grid = Grid::new(folder_grid_area(rect), APP_TILE);
        let shown = members(context.apps, folder);
        let pages = grid.page_count(shown.len());
        let scroll = open.page.value(context.now).min((pages - 1) as f32);
        let current = (open.page.target() as usize).min(pages - 1);
        let look = FolderLook {
            look: painter.look,
            size: (rect.width as u32, rect.height as u32),
            name: folder.name.clone(),
            new_name: open.new_name.clone(),
            is_name_hovered: context.hovered == Some(Target::FolderName),
        };
        let center = Point::new(rect.center().x, rect.bottom() - FOLDER_MARGIN / 2.0);
        let pages = (pages, current);
        paint_dots(
            &mut self.folder_dots,
            pages,
            (center, 1.0),
            Target::FolderPage,
            painter,
            scene,
        );
        for (place, app) in shown.into_iter().enumerate() {
            // Pages change at once because nothing hides what leaves the folder at its sides.
            if place / grid.page_size() != scroll.round() as usize {
                continue;
            }
            let tile = Tile {
                item: GridItem::App(app),
                rect: grid.tile(place % grid.page_size()),
                opacity: 1.0,
                is_highlighted: context.hovered == Some(Target::App(app)),
            };
            self.paint_tile(tile, context.apps, painter, scene);
        }
        let texture = self
            .folder_picture
            .get(look, |look| draw_folder(look, rect.size(), painter));
        scene.target(name_rect(rect), Target::FolderName);
        scene.picture(&texture, rect, 1.0);
        scene.target(rect, Target::Surface);
        let whole = Rect::from_size(screen);
        scene.picture(shade, whole, SHADE_OPACITY);
        scene.target(whole, Target::CloseFolder);
    }

    /// Draws the application under the pointer in front of everything.
    pub fn paint_dragged(&mut self, apps: &AppSystem, painter: &mut Painter, scene: &mut Scene) {
        let Some(dragged) = self.dragged else {
            return;
        };
        let size = Size::new(DRAGGED_SIZE, DRAGGED_SIZE);
        let texture = self.dragged_picture.get((painter.look, dragged.app), |(_, app)| {
            let mut canvas = painter.canvas(size);
            let icon = &apps.apps()[*app].icon;
            painter.icon(&mut canvas, &[icon, "application-x-executable"], Rect::from_size(size));
            Texture::new(&canvas)
        });
        scene.picture(&texture, Rect::centered_at(dragged.at, size), 1.0);
    }

    /// Returns where the next letter of a name goes while the user changes it.
    pub fn caret(&self, screen: Size) -> Option<Rect> {
        self.is_renaming().then(|| {
            let name = name_rect(folder_rect(screen));
            Rect::new(name.center().x, name.y, 1.0, name.height)
        })
    }
}

fn folder_rect(screen: Size) -> Rect {
    let width = FOLDER_SIZE.width.min(screen.width - FOLDER_MARGIN * 2.0);
    let height = FOLDER_SIZE.height.min(screen.height - FOLDER_HEADER_HEIGHT * 2.0);
    let rect = Rect::centered_at(Rect::from_size(screen).center(), Size::new(width, height));
    Rect::new(rect.x.round(), rect.y.round(), rect.width.floor(), rect.height.floor())
}

fn folder_grid_area(folder: Rect) -> Rect {
    let height = folder.height - FOLDER_HEADER_HEIGHT - FOLDER_MARGIN;
    Rect::new(folder.x, folder.y + FOLDER_HEADER_HEIGHT, folder.width, height)
}

fn name_rect(folder: Rect) -> Rect {
    const INSET: f32 = 12.0;
    let height = FOLDER_HEADER_HEIGHT - INSET * 2.0;
    let width = folder.width - FOLDER_HEADER_HEIGHT * 2.0;
    Rect::new(folder.x + FOLDER_HEADER_HEIGHT, folder.y + INSET, width, height)
}

/// Draws the surface of a folder with its name.
fn draw_folder(content: &FolderLook, size: Size, painter: &mut Painter) -> Texture {
    const NAME_SCALE: f32 = 1.3;
    const NAME_RADIUS: f32 = 12.0;
    const CARET_HEIGHT: f32 = 24.0;
    const BORDER_WIDTH: f32 = 2.0;
    let palette = painter.dark_palette();
    let mut canvas = painter.canvas(size);
    canvas.fill_rounded(Rect::from_size(size), FOLDER_RADIUS, palette.popover);
    let place = name_rect(Rect::from_size(size));
    let style = TextStyle::new(TEXT_SIZE * NAME_SCALE, palette.text)
        .weight(Weight::Bold)
        .align(Align::Center);
    let Some(new_name) = &content.new_name else {
        if content.is_name_hovered {
            canvas.fill_rounded(place, NAME_RADIUS, palette.control);
        }
        painter.text.draw(&mut canvas, &content.name, place, style);
        return Texture::new(&canvas);
    };
    canvas.fill_rounded(place, NAME_RADIUS, palette.control);
    canvas.stroke_rounded(place, NAME_RADIUS, BORDER_WIDTH, palette.accent);
    let width = painter.text.measure(&new_name.text, style).width.min(place.width);
    let marked = Rect::centered_at(place.center(), Size::new(width, CARET_HEIGHT));
    if new_name.is_untouched {
        canvas.fill(marked, palette.accent);
    } else {
        canvas.fill(
            Rect::new(marked.right() + 1.0, marked.y, 1.0, CARET_HEIGHT),
            palette.text,
        );
    }
    painter.text.draw(&mut canvas, &new_name.text, place, style);
    Texture::new(&canvas)
}

/// Draws a dot for each page, unless there is only one page.
fn paint_dots(
    picture: &mut Cached<(Look, usize, usize)>,
    (pages, current): (usize, usize),
    (center, opacity): (Point, f32),
    target: impl Fn(usize) -> Target,
    painter: &mut Painter,
    scene: &mut Scene,
) {
    if pages <= 1 {
        return;
    }
    let size = Size::new(pages as f32 * DOTS_HEIGHT, DOTS_HEIGHT);
    let rect = Rect::centered_at(center, size);
    let texture = picture.get((painter.look, pages, current), |_| {
        draw_page_dots(pages, current, size, painter)
    });
    scene.picture(&texture, rect, opacity);
    for page in 0..pages {
        let dot = Rect::new(rect.x + page as f32 * DOTS_HEIGHT, rect.y, DOTS_HEIGHT, DOTS_HEIGHT);
        scene.target(dot, target(page));
    }
}

fn draw_page_dots(pages: usize, current: usize, size: Size, painter: &Painter) -> Texture {
    const DOT_RADIUS: f32 = 4.0;
    let palette = painter.dark_palette();
    let mut canvas = painter.canvas(size);
    for page in 0..pages {
        let center = Point::new((page as f32 + 0.5) * size.height, size.height / 2.0);
        let color = if page == current {
            palette.text
        } else {
            palette.control_hover
        };
        canvas.fill_circle(center, DOT_RADIUS, color);
    }
    Texture::new(&canvas)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str, apps: &[&str]) -> AppFolder {
        AppFolder {
            name: name.to_owned(),
            apps: apps.iter().map(|id| (*id).to_owned()).collect(),
        }
    }

    #[test]
    fn the_first_letter_replaces_the_old_name() {
        let mut grid = AppGrid::new();
        grid.set_folders(vec![folder("Games", &["chess"])]);
        grid.open_folder(0);
        grid.start_renaming();
        grid.type_name("Fun");
        grid.erase_from_name();
        let renamed = grid.finish_renaming().expect("the name changed");
        assert_eq!(renamed[0].name, "Fu");
        grid.start_renaming();
        assert!(grid.finish_renaming().is_none());
    }

    #[test]
    fn an_open_folder_is_followed_when_others_go_away() {
        let mut grid = AppGrid::new();
        let second = folder("Second", &["b", "c"]);
        grid.set_folders(vec![folder("First", &["a"]), second.clone()]);
        grid.open_folder(1);
        grid.set_folders(vec![second]);
        assert_eq!(grid.open.as_ref().map(|open| open.index), Some(0));
        grid.set_folders(Vec::new());
        assert!(!grid.is_folder_open());
    }

    #[test]
    fn a_folder_fits_on_small_screens() {
        for screen in [Size::new(1600.0, 1000.0), Size::new(800.0, 480.0)] {
            let rect = folder_rect(screen);
            let grid = Grid::new(folder_grid_area(rect), APP_TILE);
            let last = grid.tile(grid.page_size() - 1);
            assert!(rect.x >= 0.0 && rect.right() <= screen.width && last.bottom() <= rect.bottom());
        }
    }
}
