//! The question what another program may see.

use rmutter::{Compositor, KeyPress, Keysym, ShareSource, Texture, WindowId};
use rtk::{Align, Canvas, Color, Point, Rect, Size, TextStyle, apps::AppSystem};

use super::portal::Wish;
use crate::{
    dialog_parts::{self, BUTTON_HEIGHT, Buttons, PADDING, Spoken, TITLE_HEIGHT, draw_frame},
    painter::{Cached, Look, Painter, SMALL_TEXT_SIZE, TEXT_SIZE},
    scene::Scene,
    targets::Target,
};

const COLUMNS: usize = 4;
const ROWS_IN_VIEW: usize = 2;
const TILE_SIZE: Size = Size::new(152.0, 128.0);
const TILE_SPACING: f32 = 8.0;
const TILE_RADIUS: f32 = 12.0;
const SELECTED_BORDER: f32 = 2.0;
const CURRENT_BORDER: f32 = 1.0;
const PREVIEW_MARGIN: f32 = 10.0;
const PREVIEW_HEIGHT: f32 = 84.0;
const SYMBOL_SIZE: f32 = 48.0;
const MESSAGE_SPACING: f32 = 4.0;
const MESSAGE_HEIGHT: f32 = 26.0;
const GRID_MARGIN: f32 = 14.0;
const SCROLL_BAR_WIDTH: f32 = 4.0;
const SCROLL_BAR_OPACITY: f32 = 0.4;

const GRID_TOP: f32 = PADDING + TITLE_HEIGHT + MESSAGE_SPACING + MESSAGE_HEIGHT + GRID_MARGIN;
const GRID_SIZE: Size = Size::new(
    TILE_SIZE.width * COLUMNS as f32 + TILE_SPACING * (COLUMNS as f32 - 1.0),
    TILE_SIZE.height * ROWS_IN_VIEW as f32 + TILE_SPACING * (ROWS_IN_VIEW as f32 - 1.0),
);
const WIDTH: f32 = GRID_SIZE.width + PADDING * 2.0;
const HEIGHT: f32 = GRID_TOP + GRID_SIZE.height + GRID_MARGIN + BUTTON_HEIGHT + PADDING;
const TITLE: &str = "Share the Screen";
const MEMORY_HEIGHT: f32 = 36.0;
const CHECK_SIZE: f32 = 20.0;
const CHECK_RADIUS: f32 = 6.0;
const CHECK_GAP: f32 = 10.0;

/// Returns the size of the dialog, which has one more row when the choice can be remembered.
fn dialog_size(can_be_remembered: bool) -> Size {
    let more = if can_be_remembered {
        MEMORY_HEIGHT + GRID_MARGIN
    } else {
        0.0
    };
    Size::new(WIDTH, HEIGHT + more)
}

/// Returns the place of the row that keeps the choice for the next time.
fn memory_rect() -> Rect {
    Rect::new(
        PADDING,
        GRID_TOP + GRID_SIZE.height + GRID_MARGIN,
        GRID_SIZE.width,
        MEMORY_HEIGHT,
    )
}

/// A screen or window that can be shared.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub source: ShareSource,
    pub name: String,
    pub size: Size,
}

impl Choice {
    fn window(&self) -> Option<WindowId> {
        match self.source {
            ShareSource::Window(id) => Some(id),
            ShareSource::Screen(_) => None,
        }
    }
}

/// Lists what a program may ask for, with the screens first and then the windows that were used last.
pub fn choices(compositor: &Compositor, wish: &Wish) -> Vec<Choice> {
    let screens = compositor.screens();
    let is_only = screens.len() == 1;
    let screens = screens.into_iter().filter(|_| wish.takes_screens).map(|screen| Choice {
        name: match (is_only, screen.is_main) {
            (true, _) => "Whole Screen".to_owned(),
            (false, true) => format!("Main Screen ({})", screen.name),
            (false, false) => format!("Screen {}", screen.name),
        },
        size: Size::new(screen.area.size.w as f32, screen.area.size.h as f32),
        source: ShareSource::Screen(screen.name),
    });
    let windows = compositor.recent_windows().into_iter().filter(|_| wish.takes_windows);
    let windows = windows.filter_map(|id| {
        let managed = compositor.window(id)?;
        let size = compositor.place_of(managed).size;
        Some(Choice {
            source: ShareSource::Window(id),
            name: managed.title(),
            size: Size::new(size.w as f32, size.h as f32),
        })
    });
    screens.chain(windows).collect()
}

/// Returns the name of the program that asks, as far as it is known.
pub fn asker_name(app_id: &str, apps: &AppSystem) -> String {
    let app = apps.of_window(app_id).map(|index| apps.apps()[index].name.clone());
    app.unwrap_or_else(|| "A program".to_owned())
}

pub struct Chooser {
    asker: String,
    takes_many: bool,
    choices: Vec<Choice>,
    selected: Vec<ShareSource>,
    /// The choice that the arrow keys reached.
    current: Option<usize>,
    first_row: usize,
    /// Whether the choice counts for the next time too, or nothing if the program cannot keep it.
    memory: Option<bool>,
}

#[derive(Clone, Debug, PartialEq)]
struct Tile {
    name: String,
    is_screen: bool,
    is_selected: bool,
    is_current: bool,
    is_hovered: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Content {
    look: Look,
    message: String,
    tiles: Vec<Tile>,
    first_row: usize,
    row_count: usize,
    is_ready: bool,
    memory: Option<bool>,
    is_memory_hovered: bool,
    hovered: Option<Target>,
}

/// Returns the place of a tile on the dialog, counted from the first one in view.
fn tile_rect(number: usize) -> Rect {
    let (column, row) = ((number % COLUMNS) as f32, (number / COLUMNS) as f32);
    Rect::new(
        PADDING + column * (TILE_SIZE.width + TILE_SPACING),
        GRID_TOP + row * (TILE_SIZE.height + TILE_SPACING),
        TILE_SIZE.width,
        TILE_SIZE.height,
    )
}

/// Returns the space for the picture on a tile.
fn preview_rect(tile: Rect) -> Rect {
    Rect::new(
        tile.x + PREVIEW_MARGIN,
        tile.y + PREVIEW_MARGIN,
        tile.width - PREVIEW_MARGIN * 2.0,
        PREVIEW_HEIGHT,
    )
}

/// Makes a window as large as fits into the space, but never larger than it is.
fn fitted(size: Size, space: Rect) -> Rect {
    let factor = (space.width / size.width.max(1.0))
        .min(space.height / size.height.max(1.0))
        .min(1.0);
    Rect::centered_at(space.center(), Size::new(size.width * factor, size.height * factor))
}

impl Chooser {
    pub fn new(asker: String, takes_many: bool, can_be_remembered: bool) -> Self {
        Self {
            asker,
            takes_many,
            choices: Vec::new(),
            selected: Vec::new(),
            current: None,
            first_row: 0,
            memory: can_be_remembered.then_some(false),
        }
    }

    pub fn toggle_memory(&mut self) {
        self.memory = self.memory.map(|is_on| !is_on);
    }

    pub fn is_remembered(&self) -> bool {
        self.memory == Some(true)
    }

    /// Follows windows that open, close or change while the question is open.
    pub fn update(&mut self, choices: Vec<Choice>) {
        let current = self.current.and_then(|number| self.choices.get(number));
        self.current = current.and_then(|old| choices.iter().position(|choice| choice.source == old.source));
        self.selected
            .retain(|source| choices.iter().any(|choice| choice.source == *source));
        self.choices = choices;
        self.first_row = self.first_row.min(self.last_first_row());
    }

    pub fn selected(&self) -> &[ShareSource] {
        &self.selected
    }

    fn row_count(&self) -> usize {
        self.choices.len().div_ceil(COLUMNS)
    }

    fn last_first_row(&self) -> usize {
        self.row_count().saturating_sub(ROWS_IN_VIEW)
    }

    pub fn choose(&mut self, number: usize) {
        let Some(choice) = self.choices.get(number) else {
            return;
        };
        let source = choice.source.clone();
        self.current = Some(number);
        if !self.takes_many {
            self.selected = vec![source];
        } else if self.selected.contains(&source) {
            self.selected.retain(|other| *other != source);
        } else {
            self.selected.push(source);
        }
    }

    pub fn scroll(&mut self, is_down: bool) {
        self.first_row = if is_down {
            (self.first_row + 1).min(self.last_first_row())
        } else {
            self.first_row.saturating_sub(1)
        };
    }

    pub fn key(&mut self, press: KeyPress) {
        if press.key == Keysym::r {
            self.toggle_memory();
            return;
        }
        let Some(last) = self.choices.len().checked_sub(1) else {
            return;
        };
        let next = match (press.key, self.current) {
            (Keysym::space, Some(current)) => {
                self.choose(current);
                return;
            }
            (Keysym::Left | Keysym::Right | Keysym::Up | Keysym::Down | Keysym::Tab, None) => 0,
            (Keysym::Left, Some(current)) => current.saturating_sub(1),
            (Keysym::Right | Keysym::Tab, Some(current)) => (current + 1).min(last),
            (Keysym::Up, Some(current)) => current.checked_sub(COLUMNS).unwrap_or(current),
            (Keysym::Down, Some(current)) if current + COLUMNS <= last => current + COLUMNS,
            _ => return,
        };
        self.current = Some(next);
        if !self.takes_many {
            self.choose(next);
        }
        let row = next / COLUMNS;
        self.first_row = self.first_row.clamp((row + 1).saturating_sub(ROWS_IN_VIEW), row);
    }

    /// Returns the choices in view with their numbers.
    fn in_view(&self) -> impl Iterator<Item = (usize, &Choice)> {
        let first = self.first_row * COLUMNS;
        self.choices.iter().enumerate().skip(first).take(COLUMNS * ROWS_IN_VIEW)
    }

    fn message(&self) -> String {
        if self.choices.is_empty() {
            format!("{} wants to see a window, but none is open.", self.asker)
        } else {
            format!("Choose what {} may see.", lower_first(&self.asker))
        }
    }

    /// Returns what the question says.
    pub fn spoken(&self) -> Spoken {
        Spoken::new(TITLE, self.message(), "Share")
    }

    /// Returns the name of a choice and whether it is chosen.
    pub fn spoken_choice(&self, number: usize) -> Option<(&str, bool)> {
        let choice = self.choices.get(number)?;
        Some((&choice.name, self.selected.contains(&choice.source)))
    }

    fn content(&self, look: Look, hovered: Option<Target>) -> Content {
        let tiles = self.in_view().map(|(number, choice)| Tile {
            name: choice.name.clone(),
            is_screen: choice.window().is_none(),
            is_selected: self.selected.contains(&choice.source),
            is_current: self.current == Some(number),
            is_hovered: hovered == Some(Target::ShareChoice(number)),
        });
        Content {
            look,
            message: self.message(),
            tiles: tiles.collect(),
            first_row: self.first_row,
            row_count: self.row_count(),
            is_ready: !self.selected.is_empty(),
            memory: self.memory,
            is_memory_hovered: hovered == Some(Target::ShareMemory),
            hovered: dialog_parts::hovered_button(hovered),
        }
    }

    pub fn paint(
        &self,
        picture: &mut Cached<Content>,
        (screen, hovered): (Size, Option<Target>),
        shade: &Texture,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        let size = dialog_size(self.memory.is_some());
        let place = dialog_parts::place_on(screen, size);
        if self.memory.is_some() {
            scene.target(memory_rect().translated(place.x, place.y), Target::ShareMemory);
        }
        let first = self.first_row * COLUMNS;
        for (number, choice) in self.in_view() {
            let tile = tile_rect(number - first).translated(place.x, place.y);
            if let Some(id) = choice.window() {
                scene.window(id, fitted(choice.size, preview_rect(tile)));
            }
            scene.target(tile, Target::ShareChoice(number));
        }
        let texture = picture.get(self.content(painter.look, hovered), |content| draw(content, painter));
        dialog_parts::place(&texture, size, screen, shade, scene);
    }
}

/// The name of a program stays as it is, but the words for an unknown one follow the sentence.
fn lower_first(asker: &str) -> String {
    asker
        .strip_prefix("A program")
        .map_or_else(|| asker.to_owned(), |rest| format!("a program{rest}"))
}

fn draw_tile(canvas: &mut Canvas, tile: &Tile, rect: Rect, painter: &mut Painter) {
    let palette = painter.palette();
    if tile.is_selected || tile.is_hovered {
        canvas.fill_rounded(rect, TILE_RADIUS, palette.control);
    }
    if tile.is_selected {
        let border = rect.inset(SELECTED_BORDER / 2.0);
        canvas.stroke_rounded(border, TILE_RADIUS, SELECTED_BORDER, palette.accent);
    } else if tile.is_current {
        canvas.stroke_rounded(
            rect.inset(CURRENT_BORDER / 2.0),
            TILE_RADIUS,
            CURRENT_BORDER,
            palette.dim_text,
        );
    }
    let preview = preview_rect(rect);
    if tile.is_screen {
        let symbol = Rect::centered_at(preview.center(), Size::new(SYMBOL_SIZE, SYMBOL_SIZE));
        painter.symbol(canvas, "video-display-symbolic", symbol, palette.text);
    }
    let name = Rect::new(
        preview.x,
        preview.bottom(),
        preview.width,
        rect.bottom() - preview.bottom(),
    );
    let style = TextStyle::new(SMALL_TEXT_SIZE, palette.text).align(Align::Center);
    painter.text.draw(canvas, &tile.name, name, style);
}

/// Shows which part of the rows is in view.
fn draw_scroll_bar(canvas: &mut Canvas, content: &Content, color: Color) {
    if content.row_count <= ROWS_IN_VIEW {
        return;
    }
    let row_height = GRID_SIZE.height / content.row_count as f32;
    let bar = Rect::new(
        WIDTH - PADDING / 2.0 - SCROLL_BAR_WIDTH / 2.0,
        GRID_TOP + row_height * content.first_row as f32,
        SCROLL_BAR_WIDTH,
        row_height * ROWS_IN_VIEW as f32,
    );
    canvas.fill_rounded(bar, SCROLL_BAR_WIDTH / 2.0, color.with_opacity(SCROLL_BAR_OPACITY));
}

fn draw_memory(canvas: &mut Canvas, is_on: bool, is_hovered: bool, painter: &mut Painter) {
    let palette = painter.palette();
    let row = memory_rect();
    if is_hovered {
        canvas.fill_rounded(row, TILE_RADIUS, palette.control);
    }
    let check = Rect::new(
        row.x + CHECK_GAP,
        row.y + (row.height - CHECK_SIZE) / 2.0,
        CHECK_SIZE,
        CHECK_SIZE,
    );
    if is_on {
        canvas.fill_rounded(check, CHECK_RADIUS, palette.accent);
        painter.symbol(
            canvas,
            "object-select-symbolic",
            check.inset(SELECTED_BORDER),
            palette.accent_text,
        );
    } else {
        let border = check.inset(SELECTED_BORDER / 2.0);
        canvas.stroke_rounded(border, CHECK_RADIUS, SELECTED_BORDER, palette.dim_text);
    }
    let left = check.right() + CHECK_GAP;
    let label = Rect::new(left, row.y, row.right() - left, row.height);
    let style = TextStyle::new(TEXT_SIZE, palette.text);
    painter
        .text
        .draw(canvas, "Share the same again without asking", label, style);
}

fn draw(content: &Content, painter: &mut Painter) -> Texture {
    let palette = painter.palette();
    let buttons = Buttons {
        is_ready: content.is_ready,
        ..Buttons::confirm("Share")
    };
    let size = dialog_size(content.memory.is_some());
    let mut canvas = draw_frame(size, TITLE, buttons, content.hovered, painter);
    let top = Point::new(PADDING, PADDING + TITLE_HEIGHT + MESSAGE_SPACING);
    let message = Rect::new(top.x, top.y, GRID_SIZE.width, MESSAGE_HEIGHT);
    let style = TextStyle::new(TEXT_SIZE, palette.dim_text).align(Align::Center);
    painter.text.draw(&mut canvas, &content.message, message, style);
    for (number, tile) in content.tiles.iter().enumerate() {
        draw_tile(&mut canvas, tile, tile_rect(number), painter);
    }
    draw_scroll_bar(&mut canvas, content, palette.text);
    if let Some(is_on) = content.memory {
        draw_memory(&mut canvas, is_on, content.is_memory_hovered, painter);
    }
    Texture::new(&canvas)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screens(count: usize) -> Vec<Choice> {
        let choice = |number: usize| Choice {
            source: ShareSource::Screen(number.to_string()),
            name: String::new(),
            size: Size::new(100.0, 100.0),
        };
        (0..count).map(choice).collect()
    }

    fn chooser(takes_many: bool, count: usize) -> Chooser {
        let mut chooser = Chooser::new("A program".to_owned(), takes_many, true);
        chooser.update(screens(count));
        chooser
    }

    fn press(chooser: &mut Chooser, key: Keysym) {
        chooser.key(KeyPress { key, character: None });
    }

    fn names(chooser: &Chooser) -> Vec<String> {
        let name = |source: &ShareSource| match source {
            ShareSource::Screen(name) => name.clone(),
            ShareSource::Window(_) => String::new(),
        };
        chooser.selected().iter().map(name).collect()
    }

    #[test]
    fn nothing_is_shared_before_the_user_chose() {
        let chooser = chooser(false, 1);
        assert!(chooser.selected().is_empty());
    }

    #[test]
    fn one_choice_replaces_the_other_unless_many_are_allowed() {
        let mut one = chooser(false, 3);
        one.choose(0);
        one.choose(2);
        assert_eq!(names(&one), ["2"]);
        let mut many = chooser(true, 3);
        many.choose(0);
        many.choose(2);
        assert_eq!(names(&many), ["0", "2"]);
        many.choose(0);
        assert_eq!(names(&many), ["2"], "a second click takes it back");
    }

    #[test]
    fn a_choice_is_remembered_only_when_the_user_wants_that() {
        let mut chooser = chooser(false, 1);
        assert!(!chooser.is_remembered());
        press(&mut chooser, Keysym::r);
        assert!(chooser.is_remembered());
        let mut once = Chooser::new(String::new(), false, false);
        once.toggle_memory();
        assert!(!once.is_remembered());
    }

    #[test]
    fn what_is_gone_is_not_shared() {
        let mut chooser = chooser(true, 3);
        chooser.choose(0);
        chooser.choose(2);
        chooser.update(screens(2));
        assert_eq!(names(&chooser), ["0"]);
    }

    #[test]
    fn the_keys_reach_every_choice() {
        let mut chooser = chooser(false, COLUMNS * 3 + 1);
        for _ in 0..4 {
            press(&mut chooser, Keysym::Down);
        }
        assert_eq!(names(&chooser), [(COLUMNS * 3).to_string()]);
        assert_eq!(chooser.first_row, 2, "the choice is in view");
        press(&mut chooser, Keysym::Down);
        assert_eq!(chooser.current, Some(COLUMNS * 3));
        for _ in 0..4 {
            press(&mut chooser, Keysym::Up);
        }
        assert_eq!((chooser.current, chooser.first_row), (Some(0), 0));
    }

    #[test]
    fn windows_keep_their_shape_in_the_preview() {
        let space = Rect::new(0.0, 0.0, 100.0, 80.0);
        assert_eq!(
            fitted(Size::new(400.0, 200.0), space),
            Rect::new(0.0, 15.0, 100.0, 50.0)
        );
        assert_eq!(fitted(Size::new(20.0, 10.0), space), Rect::new(40.0, 35.0, 20.0, 10.0));
    }
}
