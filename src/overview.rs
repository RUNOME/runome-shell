//! The overview: open windows, workspaces, search and applications.

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use rlibadwaita::{Animation, Easing};
use rmutter::{Compositor, Logical, ManagedWindow, Rectangle, SwipeAxis, Texture, TypedText, WindowId};
use rtk::{Align, Color, Point, Rect, Size, TextStyle, apps::AppSystem};

use crate::{
    app_grid::{APP_TILE, AppGrid, GridContext, GridItem, Tile},
    background::Background,
    dash::DashStyle,
    layout::{OverviewLayout, on_picture, picture_elsewhere, stage, to_rect},
    painter::{Cached, Look, Painter, TEXT_SIZE},
    scene::Scene,
    search::{Answer, ResultCards, Search},
    swipe::{Moved, SwipeState},
    targets::Target,
    window_layout,
};

/// Size of the message for an empty search compared with normal text.
const MESSAGE_TEXT_SCALE: f32 = 1.4;
const STAGE_DURATION: Duration = Duration::from_millis(250);
const SCROLL_DURATION: Duration = Duration::from_millis(250);
/// Room around the previews inside a workspace.
const PREVIEW_MARGIN: f32 = 36.0;
const PREVIEW_ICON_SIZE: f32 = 56.0;
const CLOSE_SIZE: f32 = 32.0;
/// Workspaces further away than this are off the screen.
const VISIBLE_NEIGHBORS: f32 = 1.5;
/// The desktop entry of the settings window.
pub const SETTINGS_APP: &str = "org.runome.Settings";
pub struct Overview {
    /// The dash that the rest makes room for.
    pub dash: DashStyle,
    stage: Animation,
    scroll: Animation,
    pub grid: AppGrid,
    pub query: String,
    /// Text the input method can still change.
    unfinished: String,
    /// Where the typed text ends in the search entry.
    caret_x: f32,
    /// The result that the user went to with the keys.
    pub key_result: Option<Target>,
    search_entry: Cached<(Look, String, String, bool)>,
    /// The icons of window previews by name and by the scale of the screen they are on.
    icons: HashMap<(String, u32), Cached<Look>>,
    title: Cached<(Look, String, u32)>,
    title_size: Size,
    close: Cached<(Look, bool)>,
    message: Cached<(Look, &'static str)>,
    cards: ResultCards,
}

struct PreviewWindow {
    id: WindowId,
    frame: Rect,
    app_id: String,
    title: String,
    is_on_all_workspaces: bool,
}

/// The windows of one workspace or screen and how they are shown.
struct Previews {
    windows: Vec<PreviewWindow>,
    screen: Rect,
    /// Where the picture of the screen is now.
    picture: Rect,
    /// The size of the picture while a window is picked.
    picking_size: Size,
    /// How far the windows moved apart, from 0 to 1.
    picked: f32,
    /// Whether the user can pick one.
    is_picking: bool,
}

fn preview_window(compositor: &Compositor, window: &ManagedWindow) -> PreviewWindow {
    PreviewWindow {
        id: window.id(),
        frame: to_rect(compositor.place_of(window)),
        app_id: window.app_id(),
        title: window.title(),
        is_on_all_workspaces: window.is_on_all_workspaces(),
    }
}

/// What the overview needs to know about the rest of the desktop.
pub struct OverviewContext<'a> {
    pub compositor: &'a Compositor,
    pub apps: &'a AppSystem,
    pub search: Option<&'a Search>,
    pub background: &'a mut Background,
    pub hovered: Option<Target>,
    pub now: Instant,
}

impl OverviewContext<'_> {
    fn for_grid(&self) -> GridContext<'_> {
        GridContext {
            apps: self.apps,
            hovered: self.hovered,
            now: self.now,
        }
    }
}

impl Overview {
    /// Creates the overview the way a new session starts, showing the windows.
    pub fn new() -> Self {
        Self {
            stage: Animation::resting_at(stage::WINDOWS, STAGE_DURATION, Easing::OutCubic),
            scroll: Animation::resting_at(0.0, SCROLL_DURATION, Easing::OutCubic),
            query: String::new(),
            unfinished: String::new(),
            caret_x: 0.0,
            key_result: None,
            search_entry: Cached::default(),
            dash: DashStyle::IN_OVERVIEW,
            grid: AppGrid::new(),
            icons: HashMap::new(),
            title: Cached::default(),
            title_size: Size::default(),
            close: Cached::default(),
            message: Cached::default(),
            cards: ResultCards::default(),
        }
    }

    fn layout(&self, screen: Size) -> OverviewLayout {
        OverviewLayout::new(screen, &self.dash)
    }

    /// Returns how far the overview is open, from 0 to 1.
    pub fn openness(&self, now: Instant) -> f32 {
        self.stage.value(now).min(1.0)
    }

    /// Returns whether the overview is open or opening.
    pub fn is_open(&self) -> bool {
        self.stage.target() > stage::DESKTOP
    }

    pub fn is_grid_open(&self) -> bool {
        self.stage.target() >= stage::APPS
    }

    pub fn is_searching(&self) -> bool {
        self.is_open() && !self.query.trim().is_empty()
    }

    pub fn is_animating(&self, now: Instant) -> bool {
        self.stage.is_running(now) || self.scroll.is_running(now) || self.grid.is_animating(now)
    }

    pub fn show(&mut self, target: f32) {
        self.start_over();
        self.stage.animate_to(target, Instant::now());
    }

    /// Forgets what was typed and opened.
    fn start_over(&mut self) {
        if !self.is_open() {
            self.grid.start_over();
        }
        self.grid.leave();
        self.query.clear();
        self.unfinished.clear();
        self.key_result = None;
    }

    /// Lets fingers take hold of the view that lies in their direction.
    pub fn take_hold(&mut self, axis: SwipeAxis, workspaces: usize, screen: Size, apps: &AppSystem) -> SwipeState {
        let now = Instant::now();
        match axis {
            SwipeAxis::Vertical => {
                let stage = self.stage.value(now);
                self.start_over();
                SwipeState::new(axis, Moved::Overview, stage, stage::APPS)
            }
            SwipeAxis::Horizontal if self.is_grid_open() => {
                let (page, last) = self.grid.view(self.layout(screen).grid, apps);
                SwipeState::new(axis, Moved::Pages, page, last)
            }
            SwipeAxis::Horizontal => {
                let last = workspaces.saturating_sub(1) as f32;
                SwipeState::new(axis, Moved::Workspaces, self.scroll.value(now), last)
            }
        }
    }

    /// Moves the view along with the fingers.
    pub fn follow_fingers(&mut self, swipe: &mut SwipeState, steps: f32) {
        let position = swipe.follow(steps);
        match swipe.moved {
            Moved::Workspaces => self.scroll.jump_to(position),
            Moved::Pages => self.grid.move_to(position),
            Moved::Overview => self.stage.jump_to(position),
        }
    }

    /// Slides to a workspace that has another number now than when the fingers left.
    pub fn settle_at_workspace(&mut self, old_number: f32, number: usize) {
        let now = Instant::now();
        let shift = number as f32 - old_number;
        self.scroll.jump_to(self.scroll.value(now) + shift);
        self.scroll.animate_to(number as f32, now);
    }

    pub fn hide(&mut self) {
        self.show(stage::DESKTOP);
    }

    /// Draws everything about applications again after some were installed or removed.
    pub fn forget_apps(&mut self) {
        self.grid.forget_apps();
        self.icons.clear();
        self.key_result = None;
    }

    pub fn scroll_to_workspace(&mut self, index: usize) {
        self.scroll.animate_to(index as f32, Instant::now());
    }

    /// Goes to the next or previous page of applications.
    pub fn step_page(&mut self, is_forward: bool, screen: Size, apps: &AppSystem) {
        let area = self.layout(screen).grid;
        self.grid.step_page(is_forward, (screen, area), apps);
    }

    pub fn type_character(&mut self, character: char) {
        self.query.push(character);
        self.key_result = None;
    }

    /// Adds text from an input method.
    pub fn type_text(&mut self, typed: TypedText) {
        if self.grid.is_renaming() {
            self.grid.type_name(&typed.finished);
            return;
        }
        self.unfinished = typed.unfinished;
        if !typed.finished.is_empty() {
            self.query.push_str(&typed.finished);
            self.key_result = None;
        }
    }

    /// Returns where the next letter of a search goes.
    pub fn caret(&self, screen: Size) -> Rect {
        if let Some(caret) = self.grid.caret(screen) {
            return caret;
        }
        let entry = self.layout(screen).search;
        Rect::new(entry.x + self.caret_x, entry.y, 1.0, entry.height)
    }

    pub fn clear_search(&mut self) {
        self.query.clear();
        self.unfinished.clear();
        self.key_result = None;
    }

    pub fn erase_character(&mut self) {
        self.query.pop();
        self.key_result = None;
    }

    /// Paints everything below the panel, including the plain desktop when the overview is closed.
    pub fn paint(&mut self, screen: Size, context: &mut OverviewContext, painter: &mut Painter, scene: &mut Scene) {
        let stage = self.stage.value(context.now);
        let layout = self.layout(screen);
        if stage > stage::DESKTOP {
            let opacity = stage.min(1.0);
            self.paint_search_entry(&layout, (opacity, context.hovered), painter, scene);
        }
        if self.is_searching() {
            self.paint_results(&layout, context, painter, scene);
        } else {
            if stage > stage::WINDOWS {
                let grid_context = context.for_grid();
                let shade = context.background.shade();
                self.grid.paint_folder(screen, &shade, grid_context, painter, scene);
                let place = (screen, layout.grid);
                self.grid
                    .paint(place, stage - stage::WINDOWS, grid_context, painter, scene);
            }
            self.paint_workspaces(&layout, stage, context, painter, scene);
        }
        let backdrop = context.background.backdrop();
        scene.picture(&backdrop, layout.screen, 1.0);
    }

    /// Paints the windows of a screen without the panel, in the part of it that is free.
    pub fn paint_elsewhere(
        &mut self,
        area: Rectangle<i32, Logical>,
        free: Rect,
        context: &mut OverviewContext,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        let screen = to_rect(area);
        let openness = self.openness(context.now);
        let is_open = self.is_open();
        let compositor = context.compositor;
        let active = compositor.workspaces().active();
        let windows = compositor
            .windows()
            .filter(|window| window.workspace() == active && compositor.is_on_screen(window, area))
            .map(|window| preview_window(compositor, window))
            .collect();
        let smallest = picture_elsewhere(screen, free);
        let previews = Previews {
            windows,
            screen,
            picture: screen.interpolate(&smallest, openness),
            picking_size: smallest.size(),
            picked: openness,
            is_picking: is_open,
        };
        self.paint_previews(&previews, context, painter, scene);
        let wallpaper = context.background.wallpaper_elsewhere(screen, true, painter);
        scene.picture(&wallpaper, previews.picture, 1.0);
        let backdrop = context.background.backdrop();
        scene.picture(&backdrop, screen, 1.0);
        if is_open {
            scene.target(screen, Target::Workspace(active));
        }
    }

    fn paint_search_entry(
        &mut self,
        layout: &OverviewLayout,
        (opacity, hovered): (f32, Option<Target>),
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        let is_clear_hovered = hovered == Some(Target::ClearSearch);
        let key = (
            painter.look,
            self.query.clone(),
            self.unfinished.clone(),
            is_clear_hovered,
        );
        let size = layout.search.size();
        let caret_x = &mut self.caret_x;
        let texture = self.search_entry.get(key, |(_, query, unfinished, _)| {
            let (texture, end) = draw_search_entry(query, unfinished, is_clear_hovered, size, painter);
            *caret_x = end;
            texture
        });
        scene.picture(&texture, layout.search, opacity);
        if !self.query.is_empty() {
            let button = clear_button(size).translated(layout.search.x, layout.search.y);
            scene.target(button, Target::ClearSearch);
        }
        scene.target(layout.search, Target::Search);
    }

    fn paint_workspaces(
        &mut self,
        layout: &OverviewLayout,
        stage: f32,
        context: &mut OverviewContext,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        let scroll = self.scroll.value(context.now);
        let count = context.compositor.workspaces().count();
        let is_open = self.is_open();
        // Windows that belong to every workspace stay where they are while the workspaces slide by.
        let is_sliding = stage == stage::DESKTOP && scroll.fract() != 0.0;
        if is_sliding {
            for window in context.compositor.windows().rev() {
                if window.is_on_all_workspaces() && !window.is_minimized() {
                    scene.window(window.id(), to_rect(context.compositor.place_of(window)));
                }
            }
        }
        for index in 0..count {
            let offset = index as f32 - scroll;
            let mut rect = layout.workspace(offset, stage);
            if stage > stage::WINDOWS {
                rect = rect.interpolate(&layout.workspace_in_row(index, count), stage - stage::WINDOWS);
            } else if offset.abs() > VISIBLE_NEIGHBORS {
                continue;
            }
            let mut windows = workspace_windows(index, stage, context.compositor);
            windows.retain(|window| !(is_sliding && window.is_on_all_workspaces));
            let previews = Previews {
                windows,
                screen: layout.screen,
                picture: rect,
                // Previews are arranged in the shape the workspace has when the windows are picked.
                picking_size: layout.workspace(0.0, stage::WINDOWS).size(),
                picked: (1.0 - (stage - stage::WINDOWS).abs()).max(0.0),
                is_picking: self.stage.target() == stage::WINDOWS,
            };
            self.paint_previews(&previews, context, painter, scene);
            let wallpaper = context
                .background
                .wallpaper(layout.screen.size(), stage > stage::DESKTOP, painter);
            scene.picture(&wallpaper, rect, 1.0);
            if is_open {
                scene.target(rect, Target::Workspace(index));
            }
        }
    }

    fn paint_previews(
        &mut self,
        previews: &Previews,
        context: &OverviewContext,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        let Previews { picture, picked, .. } = *previews;
        let frames: Vec<Rect> = previews.windows.iter().map(|window| window.frame).collect();
        let mut area = Rect::from_size(previews.picking_size).inset(PREVIEW_MARGIN);
        area.height -= PREVIEW_ICON_SIZE / 2.0;
        let places = window_layout::arrange(&frames, area);
        let shrink = picture.width / previews.picking_size.width;
        for (window, place) in previews.windows.iter().zip(&places).rev() {
            let on_desktop = on_picture(window.frame, previews.screen, picture);
            let as_preview = Rect::new(
                picture.x + place.x * shrink,
                picture.y + place.y * shrink,
                place.width * shrink,
                place.height * shrink,
            );
            let target = on_desktop.interpolate(&as_preview, picked);
            if previews.is_picking {
                self.paint_preview_details(window, target, picked, context, painter, scene);
                scene.target(target, Target::Window(window.id));
            }
            scene.window(window.id, target);
        }
    }

    fn paint_preview_details(
        &mut self,
        PreviewWindow { id, app_id, title, .. }: &PreviewWindow,
        preview: Rect,
        opacity: f32,
        context: &OverviewContext,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        let id = *id;
        let is_hovered =
            matches!(context.hovered, Some(Target::Window(hovered) | Target::CloseWindow(hovered)) if hovered == id);
        let icon_center = Point::new(preview.center().x, preview.bottom());
        let icon_rect = Rect::centered_at(icon_center, Size::new(PREVIEW_ICON_SIZE, PREVIEW_ICON_SIZE));
        if is_hovered && opacity >= 1.0 {
            let is_close_hovered = context.hovered == Some(Target::CloseWindow(id));
            let close = self.close.get((painter.look, is_close_hovered), |(_, is_hovered)| {
                draw_close(*is_hovered, painter)
            });
            let corner = Point::new(preview.right(), preview.y);
            let close_rect = Rect::centered_at(corner, Size::new(CLOSE_SIZE, CLOSE_SIZE));
            scene.picture(&close, close_rect, 1.0);
            scene.target(close_rect, Target::CloseWindow(id));
            if !title.is_empty() {
                self.paint_title(title, preview, icon_rect, painter, scene);
            }
        }
        let icon = context
            .apps
            .of_window(app_id)
            .map_or_else(|| app_id.clone(), |app| context.apps.apps()[app].icon.clone());
        let texture = self
            .icons
            .entry((icon.clone(), painter.look.scale.to_bits()))
            .or_default()
            .get(painter.look, |_| {
                let mut canvas = painter.canvas(icon_rect.size());
                let rect = Rect::from_size(icon_rect.size());
                painter.icon(&mut canvas, &[&icon, "application-x-executable"], rect);
                Texture::new(&canvas)
            });
        scene.picture(&texture, icon_rect, opacity);
    }

    fn paint_title(&mut self, title: &str, preview: Rect, icon: Rect, painter: &mut Painter, scene: &mut Scene) {
        const MIN_WIDTH: f32 = 160.0;
        const MARGIN: f32 = 6.0;
        let max_width = preview.width.max(MIN_WIDTH).round();
        let mut size = self.title_size;
        let key = (painter.look, title.to_owned(), max_width as u32);
        let texture = self.title.get(key, |(_, title, _)| {
            let (texture, new_size) = painter.label(title, max_width);
            size = new_size;
            texture
        });
        self.title_size = size;
        let center = Point::new(preview.center().x, icon.bottom() + MARGIN + size.height / 2.0);
        scene.picture(&texture, Rect::centered_at(center, size), 1.0);
    }

    /// Lists what the search shows from the top to the bottom.
    pub fn results(&self, apps: &AppSystem, search: Option<&Search>) -> Vec<Target> {
        const MAX_APPS: usize = 6;
        let found = apps.search(&self.query).into_iter().take(MAX_APPS).map(Target::App);
        let answers = search.into_iter().flat_map(Search::answers).enumerate();
        let others = answers.flat_map(|(answer, found)| {
            let results = 0..found.results.len();
            results.map(move |result| Target::SearchResult { answer, result })
        });
        found.chain(others).collect()
    }

    /// Returns the result that the Enter key opens, which is the first one until the user goes to another.
    pub fn marked_result(&self, apps: &AppSystem, search: Option<&Search>) -> Option<Target> {
        if !self.is_searching() {
            return None;
        }
        let results = self.results(apps, search);
        let is_there = |target: &Target| match target {
            Target::SearchApp(answer) => search.is_some_and(|search| search.answer(*answer).is_some()),
            _ => results.contains(target),
        };
        self.key_result.filter(is_there).or_else(|| results.first().copied())
    }

    fn paint_results(
        &mut self,
        layout: &OverviewLayout,
        context: &OverviewContext,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        const SPACING: f32 = 12.0;
        let results = self.results(context.apps, context.search);
        if results.is_empty() {
            let is_waiting = context.search.is_some_and(Search::is_waiting);
            let message = if is_waiting { "Searching…" } else { "No Results" };
            self.paint_message(message, layout.results, painter, scene);
            return;
        }
        let hovered = context.hovered.filter(|target| target.is_found());
        let marked = hovered.or_else(|| self.marked_result(context.apps, context.search));
        let apps: Vec<Target> = results
            .into_iter()
            .filter(|target| matches!(target, Target::App(_)))
            .collect();
        let width = apps.len() as f32 * (APP_TILE.width + SPACING) - SPACING;
        let mut x = layout.results.center().x - width / 2.0;
        for target in &apps {
            let Target::App(app) = *target else {
                continue;
            };
            let tile = Tile {
                item: GridItem::App(app),
                rect: Rect::new(x.round(), layout.results.y, APP_TILE.width, APP_TILE.height),
                opacity: 1.0,
                is_highlighted: marked == Some(*target),
            };
            self.grid.paint_tile(tile, context.apps, painter, scene);
            x += APP_TILE.width + SPACING;
        }
        let Some(search) = context.search else {
            return;
        };
        let used = if apps.is_empty() {
            0.0
        } else {
            APP_TILE.height + SPACING
        };
        let area = layout.results;
        let area = Rect::new(area.x, area.y + used, area.width, area.height - used);
        let answers: Vec<&Answer> = search.answers().collect();
        let marked = (marked, context.apps);
        self.cards.paint(&answers, area, marked, painter, scene);
    }

    /// Shows a text in place of results.
    fn paint_message(&mut self, message: &'static str, area: Rect, painter: &mut Painter, scene: &mut Scene) {
        let size = Size::new(area.width, APP_TILE.height);
        let texture = self.message.get((painter.look, message), |_| {
            let mut canvas = painter.canvas(size);
            let color = painter.dark_palette().dim_text;
            let style = TextStyle::new(TEXT_SIZE * MESSAGE_TEXT_SCALE, color).align(Align::Center);
            painter.text.draw(&mut canvas, message, Rect::from_size(size), style);
            Texture::new(&canvas)
        });
        let rect = Rect::new(area.x, area.y, size.width, size.height);
        scene.picture(&texture, rect, 1.0);
    }
}

/// Lists what a workspace of the main screen shows.
fn workspace_windows(workspace: usize, stage: f32, compositor: &Compositor) -> Vec<PreviewWindow> {
    compositor
        .windows()
        .filter(|window| window.workspace() == workspace || window.is_on_all_workspaces())
        // A window on another screen may still reach into this one, but has no preview here.
        .filter(|window| stage == stage::DESKTOP || compositor.is_on_main_screen(window))
        .filter(|window| stage > stage::DESKTOP || !window.is_minimized())
        .map(|window| preview_window(compositor, window))
        .collect()
}

/// Returns where the button is that empties a search entry of a size.
fn clear_button(entry: Size) -> Rect {
    const MARGIN: f32 = 6.0;
    let side = entry.height - MARGIN * 2.0;
    Rect::new(entry.width - MARGIN - side, MARGIN, side, side)
}

/// Draws the search entry and returns where its text ends.
fn draw_search_entry(
    query: &str,
    unfinished: &str,
    is_clear_hovered: bool,
    size: Size,
    painter: &mut Painter,
) -> (Texture, f32) {
    const SYMBOL_SIZE: f32 = 16.0;
    const SYMBOL_MARGIN: f32 = 14.0;
    const TEXT_MARGIN: f32 = 10.0;
    const CURSOR_HEIGHT: f32 = 18.0;
    const UNDERLINE_HEIGHT: f32 = 1.0;
    const RING_WIDTH: f32 = 2.0;
    let palette = painter.dark_palette();
    let mut canvas = painter.canvas(size);
    canvas.fill_rounded(Rect::from_size(size), size.height / 2.0, palette.control);
    let symbol = Rect::new(
        SYMBOL_MARGIN,
        (size.height - SYMBOL_SIZE) / 2.0,
        SYMBOL_SIZE,
        SYMBOL_SIZE,
    );
    painter.symbol(&mut canvas, "edit-find-symbolic", symbol, palette.dim_text);
    let x = symbol.right() + TEXT_MARGIN;
    let room = Rect::new(x, 0.0, size.width - x - SYMBOL_MARGIN, size.height);
    if query.is_empty() && unfinished.is_empty() {
        let style = TextStyle::new(TEXT_SIZE, palette.dim_text);
        painter.text.draw(&mut canvas, "Type to search", room, style);
        return (Texture::new(&canvas), x);
    }
    canvas.stroke_rounded(Rect::from_size(size), size.height / 2.0, RING_WIDTH, palette.accent);
    let clear = clear_button(size);
    if !query.is_empty() {
        if is_clear_hovered {
            canvas.fill_rounded(clear, clear.height / 2.0, palette.control_hover);
        }
        let place = Rect::centered_at(clear.center(), Size::new(SYMBOL_SIZE, SYMBOL_SIZE));
        painter.symbol(&mut canvas, "edit-clear-symbolic", place, palette.text);
    }
    let room = Rect::new(x, 0.0, clear.x - x - TEXT_MARGIN, size.height);
    let style = TextStyle::new(TEXT_SIZE, palette.text);
    let text = format!("{query}{unfinished}");
    painter.text.draw(&mut canvas, &text, room, style);
    let start = painter.text.measure(query, style).width.min(room.width);
    let width = painter.text.measure(&text, style).width.min(room.width);
    let underline_y = (size.height + CURSOR_HEIGHT) / 2.0;
    canvas.fill(
        Rect::new(x + start, underline_y, width - start, UNDERLINE_HEIGHT),
        palette.text,
    );
    let cursor = Rect::new(x + width + 1.0, (size.height - CURSOR_HEIGHT) / 2.0, 1.0, CURSOR_HEIGHT);
    canvas.fill(cursor, palette.text);
    (Texture::new(&canvas), cursor.x)
}

fn draw_close(is_hovered: bool, painter: &Painter) -> Texture {
    const ARM: f32 = 5.0;
    const LINE_WIDTH: f32 = 2.0;
    let size = Size::new(CLOSE_SIZE, CLOSE_SIZE);
    let mut canvas = painter.canvas(size);
    let center = Point::new(CLOSE_SIZE / 2.0, CLOSE_SIZE / 2.0);
    let background = if is_hovered { 0x5a_5a_5e } else { 0x46_46_4a };
    canvas.fill_circle(center, CLOSE_SIZE / 2.0, Color::from_rgb(background));
    let end = |x: f32, y: f32| Point::new(center.x + x * ARM, center.y + y * ARM);
    canvas.stroke_lines(&[end(-1.0, -1.0), end(1.0, 1.0)], LINE_WIDTH, Color::WHITE);
    canvas.stroke_lines(&[end(1.0, -1.0), end(-1.0, 1.0)], LINE_WIDTH, Color::WHITE);
    Texture::new(&canvas)
}

#[cfg(test)]
mod tests {
    use rtk::apps::App;

    use super::*;
    use crate::layout::Grid;

    const SCREEN: Size = Size::new(1600.0, 1000.0);

    #[test]
    fn fingers_open_the_overview_as_far_as_they_go() {
        let mut overview = Overview::new();
        overview.stage.jump_to(stage::DESKTOP);
        let apps = AppSystem::from_apps(Vec::new());
        let mut swipe = overview.take_hold(SwipeAxis::Vertical, 1, SCREEN, &apps);
        overview.follow_fingers(&mut swipe, 0.4);
        assert!((overview.openness(Instant::now()) - 0.4).abs() < f32::EPSILON);
        overview.follow_fingers(&mut swipe, 5.0);
        assert!(overview.is_grid_open());
        overview.show(swipe.stop(None));
        assert!(!overview.is_open());
    }

    #[test]
    fn workspaces_slide_on_when_an_empty_one_before_them_goes_away() {
        let mut overview = Overview::new();
        overview.scroll.jump_to(1.7);
        overview.settle_at_workspace(2.0, 1);
        let shown = overview.scroll.value(Instant::now());
        assert!((0.6..=1.0).contains(&shown), "{shown}");
        assert_eq!(overview.scroll.target(), 1.0);
    }

    #[test]
    fn typing_starts_a_search_and_closing_ends_it() {
        let mut overview = Overview::new();
        overview.type_character('f');
        assert!(overview.is_searching());
        overview.hide();
        assert!(!overview.is_searching() && overview.query.is_empty());
    }

    #[test]
    fn unfinished_text_is_replaced_and_not_searched_for() {
        let mut overview = Overview::new();
        let typed = |finished: &str, unfinished: &str| TypedText {
            finished: finished.to_owned(),
            unfinished: unfinished.to_owned(),
        };
        overview.type_text(typed("", "ni"));
        assert!(!overview.is_searching());
        overview.type_text(typed("你好", ""));
        assert_eq!((overview.query.as_str(), overview.unfinished.as_str()), ("你好", ""));
        overview.type_text(typed("", "ha"));
        overview.hide();
        assert!(overview.query.is_empty() && overview.unfinished.is_empty());
    }

    #[test]
    fn the_grid_stops_at_the_last_page() {
        let screen = Size::new(1600.0, 1000.0);
        let mut overview = Overview::new();
        let area = overview.layout(screen).grid;
        let count = Grid::new(area, APP_TILE).page_size() + 1;
        let apps = (0..count).map(|number| App::named(number.to_string(), ""));
        let apps = AppSystem::from_apps(apps.collect());
        for _ in 0..3 {
            overview.step_page(true, screen, &apps);
        }
        assert_eq!(overview.grid.page(), 1);
        assert!(Grid::new(area, APP_TILE).tile(0).y > crate::layout::PANEL_HEIGHT);
    }
}
