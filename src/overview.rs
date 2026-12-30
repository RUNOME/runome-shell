//! The overview: open windows, workspaces, search and applications.

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use rlibadwaita::{Animation, Easing};
use rmutter::{Compositor, Texture, TypedText, WindowId};
use rtk::{Align, Color, Point, Rect, Size, TextStyle, apps::AppSystem};

use crate::{
    background::Background,
    dash::DashStyle,
    layout::{Grid, OverviewLayout, stage, to_rect},
    painter::{Cached, Look, Painter, TEXT_SIZE},
    scene::Scene,
    targets::Target,
    window_layout,
};

/// Size of the message for an empty search compared with normal text.
const MESSAGE_TEXT_SCALE: f32 = 1.4;
const STAGE_DURATION: Duration = Duration::from_millis(250);
const SCROLL_DURATION: Duration = Duration::from_millis(250);
/// How far the applications move while they appear.
const GRID_SLIDE: f32 = 88.0;
const APP_TILE: Size = Size::new(124.0, 128.0);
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
    page: Animation,
    pub query: String,
    /// Text the input method can still change.
    unfinished: String,
    /// Where the typed text ends in the search entry.
    caret_x: f32,
    pub selected_result: usize,
    search_entry: Cached<(Look, String, String)>,
    tiles: HashMap<usize, Cached<(Look, bool)>>,
    dots: Cached<(Look, usize, usize)>,
    /// Icons, titles and close buttons of window previews.
    icons: HashMap<String, Cached<Look>>,
    title: Cached<(Look, String, u32)>,
    title_size: Size,
    close: Cached<(Look, bool)>,
    no_results: Cached<Look>,
}

/// An application in the grid or the search results.
struct AppTile {
    app: usize,
    rect: Rect,
    opacity: f32,
    is_highlighted: bool,
}

/// What the overview needs to know about the rest of the desktop.
pub struct OverviewContext<'a> {
    pub compositor: &'a Compositor,
    pub apps: &'a AppSystem,
    pub background: &'a mut Background,
    pub hovered: Option<Target>,
    pub now: Instant,
}

impl Overview {
    /// Creates the overview the way a new session starts, showing the windows.
    pub fn new() -> Self {
        Self {
            stage: Animation::resting_at(stage::WINDOWS, STAGE_DURATION, Easing::OutCubic),
            scroll: Animation::resting_at(0.0, SCROLL_DURATION, Easing::OutCubic),
            page: Animation::resting_at(0.0, SCROLL_DURATION, Easing::OutCubic),
            query: String::new(),
            unfinished: String::new(),
            caret_x: 0.0,
            selected_result: 0,
            search_entry: Cached::default(),
            dash: DashStyle::IN_OVERVIEW,
            tiles: HashMap::new(),
            dots: Cached::default(),
            icons: HashMap::new(),
            title: Cached::default(),
            title_size: Size::default(),
            close: Cached::default(),
            no_results: Cached::default(),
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
        self.stage.is_running(now) || self.scroll.is_running(now) || self.page.is_running(now)
    }

    pub fn show(&mut self, target: f32) {
        if !self.is_open() {
            self.page.jump_to(0.0);
        }
        self.query.clear();
        self.unfinished.clear();
        self.selected_result = 0;
        self.stage.animate_to(target, Instant::now());
    }

    pub fn hide(&mut self) {
        self.show(stage::DESKTOP);
    }

    /// Draws everything about applications again after some were installed or removed.
    pub fn forget_apps(&mut self) {
        self.tiles.clear();
        self.icons.clear();
        self.selected_result = 0;
    }

    pub fn scroll_to_workspace(&mut self, index: usize) {
        self.scroll.animate_to(index as f32, Instant::now());
    }

    pub fn show_page(&mut self, page: usize) {
        self.page.animate_to(page as f32, Instant::now());
    }

    /// Goes to the next or previous page of applications.
    pub fn step_page(&mut self, is_forward: bool, screen: Size, app_count: usize) {
        let last = app_grid(&self.layout(screen)).page_count(app_count) - 1;
        let current = self.page.target() as usize;
        let page = if is_forward {
            (current + 1).min(last)
        } else {
            current.saturating_sub(1)
        };
        self.show_page(page);
    }

    pub fn type_character(&mut self, character: char) {
        self.query.push(character);
        self.selected_result = 0;
    }

    /// Adds text from an input method.
    pub fn type_text(&mut self, typed: TypedText) {
        self.unfinished = typed.unfinished;
        if !typed.finished.is_empty() {
            self.query.push_str(&typed.finished);
            self.selected_result = 0;
        }
    }

    /// Returns where the next letter of a search goes.
    pub fn caret(&self, screen: Size) -> Rect {
        let entry = self.layout(screen).search;
        Rect::new(entry.x + self.caret_x, entry.y, 1.0, entry.height)
    }

    pub fn erase_character(&mut self) {
        self.query.pop();
        self.selected_result = 0;
    }

    /// Paints everything below the panel, including the plain desktop when the overview is closed.
    pub fn paint(&mut self, screen: Size, context: &mut OverviewContext, painter: &mut Painter, scene: &mut Scene) {
        let stage = self.stage.value(context.now);
        let layout = self.layout(screen);
        if stage > stage::DESKTOP {
            let opacity = stage.min(1.0);
            self.paint_search_entry(&layout, opacity, painter, scene);
        }
        if self.is_searching() {
            self.paint_results(&layout, context, painter, scene);
        } else {
            if stage > stage::WINDOWS {
                self.paint_grid(screen, &layout, stage - stage::WINDOWS, context, painter, scene);
            }
            self.paint_workspaces(&layout, stage, context, painter, scene);
        }
        let backdrop = context.background.backdrop(painter);
        scene.picture(&backdrop, layout.screen, 1.0);
    }

    fn paint_search_entry(&mut self, layout: &OverviewLayout, opacity: f32, painter: &mut Painter, scene: &mut Scene) {
        let key = (painter.look, self.query.clone(), self.unfinished.clone());
        let size = layout.search.size();
        let caret_x = &mut self.caret_x;
        let texture = self.search_entry.get(key, |(_, query, unfinished)| {
            let (texture, end) = draw_search_entry(query, unfinished, size, painter);
            *caret_x = end;
            texture
        });
        scene.picture(&texture, layout.search, opacity);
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
        for index in 0..count {
            let offset = index as f32 - scroll;
            if offset.abs() > VISIBLE_NEIGHBORS {
                continue;
            }
            let rect = layout.workspace(offset, stage);
            self.paint_windows(index, rect, layout, stage, context, painter, scene);
            let wallpaper = context
                .background
                .wallpaper(layout.screen.size(), stage > stage::DESKTOP, painter);
            scene.picture(&wallpaper, rect, 1.0);
            if is_open {
                scene.target(rect, Target::Workspace(index));
            }
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "all of it changes from one workspace to the next"
    )]
    fn paint_windows(
        &mut self,
        workspace: usize,
        rect: Rect,
        layout: &OverviewLayout,
        stage: f32,
        context: &OverviewContext,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        let windows: Vec<(WindowId, Rect, String, String)> = context
            .compositor
            .windows()
            .filter(|window| window.workspace() == workspace)
            // A window on another screen may still reach into this one, but has no preview here.
            .filter(|window| stage == stage::DESKTOP || context.compositor.is_on_main_screen(window))
            .filter(|window| stage > stage::DESKTOP || !window.is_minimized())
            .map(|window| {
                (
                    window.id(),
                    to_rect(context.compositor.place_of(window)),
                    window.app_id(),
                    window.title(),
                )
            })
            .collect();
        let frames: Vec<Rect> = windows.iter().map(|(_, frame, ..)| *frame).collect();
        // Previews are arranged in the shape the workspace has when the windows are picked.
        let picking_rect = layout.workspace(0.0, stage::WINDOWS);
        let mut area = Rect::from_size(picking_rect.size()).inset(PREVIEW_MARGIN);
        area.height -= PREVIEW_ICON_SIZE / 2.0;
        let places = window_layout::arrange(&frames, area);
        let picked = (1.0 - (stage - stage::WINDOWS).abs()).max(0.0);
        let shrink = rect.width / picking_rect.width;
        let is_picking = self.stage.target() == stage::WINDOWS;
        for ((id, frame, app_id, title), place) in windows.iter().zip(&places).rev() {
            let on_desktop = layout.on_workspace(*frame, rect);
            let as_preview = Rect::new(
                rect.x + place.x * shrink,
                rect.y + place.y * shrink,
                place.width * shrink,
                place.height * shrink,
            );
            let target = on_desktop.interpolate(&as_preview, picked);
            if is_picking {
                self.paint_preview_details(*id, target, picked, app_id, title, context, painter, scene);
                scene.target(target, Target::Window(*id));
            }
            scene.window(*id, target);
        }
    }

    #[expect(clippy::too_many_arguments, reason = "the parts describe one preview")]
    fn paint_preview_details(
        &mut self,
        id: WindowId,
        preview: Rect,
        opacity: f32,
        app_id: &str,
        title: &str,
        context: &OverviewContext,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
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
            .map_or_else(|| app_id.to_owned(), |app| context.apps.apps()[app].icon.clone());
        let texture = self.icons.entry(icon.clone()).or_default().get(painter.look, |_| {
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

    fn paint_app(&mut self, tile: AppTile, context: &OverviewContext, painter: &mut Painter, scene: &mut Scene) {
        let AppTile {
            app,
            rect,
            opacity,
            is_highlighted,
        } = tile;
        let entry = &context.apps.apps()[app];
        let texture = self
            .tiles
            .entry(app)
            .or_default()
            .get((painter.look, is_highlighted), |_| {
                painter.app_tile(&entry.name, &entry.icon, APP_TILE, is_highlighted)
            });
        scene.picture(&texture, rect, opacity);
        scene.target(rect, Target::App(app));
    }

    fn paint_grid(
        &mut self,
        screen: Size,
        layout: &OverviewLayout,
        opacity: f32,
        context: &OverviewContext,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        const DOTS_HEIGHT: f32 = 24.0;
        let grid = app_grid(layout);
        let count = context.apps.apps().len();
        let pages = grid.page_count(count);
        let scroll = self.page.value(context.now);
        if pages > 1 {
            let current = self.page.target() as usize;
            let size = Size::new(pages as f32 * DOTS_HEIGHT, DOTS_HEIGHT);
            let center = Point::new(layout.grid.center().x, layout.grid.bottom() - DOTS_HEIGHT / 2.0);
            let rect = Rect::centered_at(center, size);
            let texture = self.dots.get((painter.look, pages, current), |(_, pages, current)| {
                draw_page_dots(*pages, *current, size, painter)
            });
            scene.picture(&texture, rect, opacity);
            for page in 0..pages {
                let dot = Rect::new(rect.x + page as f32 * DOTS_HEIGHT, rect.y, DOTS_HEIGHT, DOTS_HEIGHT);
                scene.target(dot, Target::GridPage(page));
            }
        }
        let slide = (1.0 - opacity) * GRID_SLIDE;
        for app in 0..count {
            let offset = (app / grid.page_size()) as f32 - scroll;
            if offset.abs() >= 1.0 {
                continue;
            }
            let rect = grid
                .tile(app % grid.page_size())
                .translated(offset * screen.width, slide);
            let tile = AppTile {
                app,
                rect,
                opacity,
                is_highlighted: context.hovered == Some(Target::App(app)),
            };
            self.paint_app(tile, context, painter, scene);
        }
    }

    fn paint_results(
        &mut self,
        layout: &OverviewLayout,
        context: &OverviewContext,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        const MAX_RESULTS: usize = 6;
        const SPACING: f32 = 12.0;
        let found = context.apps.search(&self.query);
        let found = &found[..found.len().min(MAX_RESULTS)];
        if found.is_empty() {
            let size = Size::new(layout.results.width, APP_TILE.height);
            let texture = self.no_results.get(painter.look, |_| {
                let mut canvas = painter.canvas(size);
                let style = TextStyle::new(TEXT_SIZE * MESSAGE_TEXT_SCALE, painter.dark_palette().dim_text)
                    .align(Align::Center);
                painter
                    .text
                    .draw(&mut canvas, "No Results", Rect::from_size(size), style);
                Texture::new(&canvas)
            });
            let rect = Rect::new(layout.results.x, layout.results.y, size.width, size.height);
            scene.picture(&texture, rect, 1.0);
            return;
        }
        let width = found.len() as f32 * (APP_TILE.width + SPACING) - SPACING;
        let mut x = layout.results.center().x - width / 2.0;
        for (place, app) in found.iter().enumerate() {
            let rect = Rect::new(x.round(), layout.results.y, APP_TILE.width, APP_TILE.height);
            let is_highlighted = place == self.selected_result || context.hovered == Some(Target::App(*app));
            let tile = AppTile {
                app: *app,
                rect,
                opacity: 1.0,
                is_highlighted,
            };
            self.paint_app(tile, context, painter, scene);
            x += APP_TILE.width + SPACING;
        }
    }
}

fn app_grid(layout: &OverviewLayout) -> Grid {
    Grid::new(layout.grid, APP_TILE)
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

/// Draws the search entry and returns where its text ends.
fn draw_search_entry(query: &str, unfinished: &str, size: Size, painter: &mut Painter) -> (Texture, f32) {
    const SYMBOL_SIZE: f32 = 16.0;
    const SYMBOL_MARGIN: f32 = 14.0;
    const TEXT_MARGIN: f32 = 10.0;
    const CURSOR_HEIGHT: f32 = 18.0;
    const UNDERLINE_HEIGHT: f32 = 1.0;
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
    use super::*;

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
        let apps = app_grid(&overview.layout(screen)).page_size() + 1;
        for _ in 0..3 {
            overview.step_page(true, screen, apps);
        }
        assert_eq!(overview.page.target(), 1.0);
        assert!(app_grid(&overview.layout(screen)).tile(0).y > crate::layout::PANEL_HEIGHT);
    }
}
