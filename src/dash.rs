//! The bar with the favorite and the running applications, in the overview or always on the screen.

use std::time::{Duration, Instant};

use rlibadwaita::{Animation, Easing};
use rmutter::{Compositor, Texture};
use rtk::{Canvas, Color, Point, Rect, Size, apps::AppSystem};
use runome_settings_daemon::{Settings, settings::DockPlace};

use crate::{
    background::OVERVIEW_COLOR,
    layout::to_rect,
    overview::SETTINGS_APP,
    painter::{Cached, Look, Painter},
    scene::Scene,
    targets::Target,
};

const REVEAL_DURATION: Duration = Duration::from_millis(200);
/// Free space around an icon inside its tile.
const TILE_MARGIN: f32 = 12.0;
/// Free space at both ends of the bar.
const END_PADDING: f32 = 10.0;
const SEPARATOR_LENGTH: f32 = 17.0;
const MIN_TILE: f32 = 20.0;
/// How close to the edge of the screen the pointer calls a hidden bar.
const EDGE_DISTANCE: f32 = 1.0;
/// The most windows that get a dot of their own.
const MAX_DOTS: usize = 4;
const LABEL_MAX_WIDTH: f32 = 320.0;
/// Applications in the bar before the user changes it, as desktop entry names of which the first installed one counts.
const FAVORITES: &[&[&str]] = &[
    &["firefox", "org.mozilla.firefox"],
    &["org.runome.Nautilus", "org.gnome.Nautilus"],
    &["org.gnome.Calendar"],
    &["org.runome.TextEditor", "org.gnome.TextEditor"],
    &["org.runome.Console", "org.gnome.Console"],
    &[SETTINGS_APP, "org.gnome.Settings"],
];

/// The side of the screen the bar is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
    Bottom,
}

/// When the bar is on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    InOverview,
    Always,
    /// Until a window needs the space.
    AutoHidden,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DashStyle {
    pub edge: Edge,
    pub presence: Presence,
    icon: f32,
    /// How far the bar reaches into the screen.
    thickness: f32,
    /// Distance from the edge of the screen.
    margin: f32,
    radius: f32,
    /// Whether the bar fills its side of the screen.
    is_full_length: bool,
    /// Whether every screen has the bar, and not only the main one.
    pub is_on_all_screens: bool,
}

impl DashStyle {
    /// The bar that only the overview shows.
    pub const IN_OVERVIEW: Self = Self {
        edge: Edge::Bottom,
        presence: Presence::InOverview,
        icon: 56.0,
        thickness: 88.0,
        margin: 12.0,
        radius: 28.0,
        is_full_length: false,
        is_on_all_screens: false,
    };

    pub fn new(settings: &Settings) -> Self {
        const THICKNESS_MARGIN: f32 = 6.0;
        const FLOATING_MARGIN: f32 = 6.0;
        const FLOATING_RADIUS: f32 = 18.0;
        let edge = match settings.dock_place {
            DockPlace::OverviewOnly => return Self::IN_OVERVIEW,
            DockPlace::Left => Edge::Left,
            DockPlace::Right => Edge::Right,
            DockPlace::Bottom => Edge::Bottom,
        };
        let icon = settings.dock_icon_size as f32;
        let is_full_length = settings.is_dock_full_length;
        let (margin, radius) = if is_full_length {
            (0.0, 0.0)
        } else {
            (FLOATING_MARGIN, FLOATING_RADIUS)
        };
        Self {
            edge,
            presence: if settings.is_dock_auto_hidden {
                Presence::AutoHidden
            } else {
                Presence::Always
            },
            icon,
            thickness: icon + TILE_MARGIN + THICKNESS_MARGIN,
            margin,
            radius,
            is_full_length,
            is_on_all_screens: settings.is_dock_on_all_screens,
        }
    }

    /// Returns how much of the screen the bar takes with the space around it.
    pub fn depth(&self) -> f32 {
        let outside = if self.presence == Presence::InOverview {
            1.0
        } else {
            2.0
        };
        self.thickness + self.margin * outside
    }

    fn is_vertical(&self) -> bool {
        self.edge != Edge::Bottom
    }

    /// Returns the part of the screen that is free for everything else in the overview.
    pub fn free_area(&self, screen: Size) -> Rect {
        let depth = self.depth();
        match self.edge {
            Edge::Left => Rect::new(depth, 0.0, screen.width - depth, screen.height),
            Edge::Right => Rect::new(0.0, 0.0, screen.width - depth, screen.height),
            Edge::Bottom => Rect::new(0.0, 0.0, screen.width, screen.height - depth),
        }
    }

    /// Returns the direction in which the bar leaves the screen.
    fn way_out(&self) -> (f32, f32) {
        match self.edge {
            Edge::Left => (-1.0, 0.0),
            Edge::Right => (1.0, 0.0),
            Edge::Bottom => (0.0, 1.0),
        }
    }
}

/// Where everything in the bar is, counted from its corner.
#[derive(Clone, Debug, PartialEq)]
struct DashLayout {
    /// The bar on the screen.
    bar: Rect,
    /// Every application, then the button for all of them.
    tiles: Vec<Rect>,
    separator: Option<Point>,
    icon: f32,
}

impl DashLayout {
    /// Fits the tiles into the part of the screen that is free, smaller when there are many.
    fn new(style: &DashStyle, (room, top): (Size, f32), app_count: usize, separator: Option<usize>) -> Self {
        let is_vertical = style.is_vertical();
        let side = if is_vertical { room.height - top } else { room.width };
        let longest = side - style.margin * 2.0;
        let separator_length = if separator.is_some() { SEPARATOR_LENGTH } else { 0.0 };
        let extra = separator_length + END_PADDING * 2.0;
        let tile_count = (app_count + 1) as f32;
        let tile = (style.icon + TILE_MARGIN)
            .min((longest - extra) / tile_count)
            .max(MIN_TILE);
        let length = if style.is_full_length {
            longest
        } else {
            tile_count * tile + extra
        };
        let start = (side - length) / 2.0;
        let bar = match style.edge {
            Edge::Left => Rect::new(style.margin, top + start, style.thickness, length),
            Edge::Right => {
                let x = room.width - style.margin - style.thickness;
                Rect::new(x, top + start, style.thickness, length)
            }
            Edge::Bottom => {
                let y = room.height - style.margin - style.thickness;
                Rect::new(start, y, length, style.thickness)
            }
        };
        let place = |along: f32| {
            if is_vertical {
                Rect::new(0.0, along, style.thickness, tile)
            } else {
                Rect::new(along, 0.0, tile, style.thickness)
            }
        };
        let along = |index: usize| {
            let is_after = separator.is_some_and(|first| index >= first);
            END_PADDING + index as f32 * tile + if is_after { separator_length } else { 0.0 }
        };
        let mut tiles: Vec<Rect> = (0..app_count).map(|index| place(along(index))).collect();
        // The button for all applications goes to the far end of a bar that fills its side.
        tiles.push(place(length - END_PADDING - tile));
        let separator = separator.map(|first| {
            let middle = along(first) - separator_length / 2.0;
            if is_vertical {
                Point::new(style.thickness / 2.0, middle)
            } else {
                Point::new(middle, style.thickness / 2.0)
            }
        });
        Self {
            bar,
            tiles,
            separator,
            icon: tile - TILE_MARGIN,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DashItem {
    app: usize,
    window_count: usize,
}

#[derive(Clone, Debug, PartialEq)]
struct DashContent {
    look: Look,
    style: DashStyle,
    layout: DashLayout,
    items: Vec<DashItem>,
    /// The application of the window in use.
    focused: Option<usize>,
    hovered: Option<Target>,
    is_grid_open: bool,
    /// Whether it looks like the overview, which is behind it.
    is_in_overview: bool,
}

/// What the bar needs to know about the rest of the desktop.
pub struct DashContext<'a> {
    pub compositor: &'a Compositor,
    pub apps: &'a AppSystem,
    pub hovered: Option<Target>,
    pub now: Instant,
    /// Where the screen starts.
    pub corner: Point,
    /// The part of the screen that no keyboard covers.
    pub room: Size,
    /// How much of the upper edge the panel takes.
    pub top: f32,
    /// How far the overview is open, from 0 to 1.
    pub openness: f32,
    pub is_grid_open: bool,
}

pub struct Dash {
    style: DashStyle,
    picture: Cached<DashContent>,
    label: Cached<(Look, String)>,
    label_size: Size,
    /// How much of a hidden bar is in sight, from 0 to 1.
    reveal: Animation,
    /// Where the bar was drawn last, or nothing while it is out of sight.
    shown: Option<Rect>,
    /// Whether the pointer keeps a hidden bar in sight.
    is_called: bool,
    /// The desktop entries the user pinned, or nothing before the first change.
    own_pins: Option<Vec<String>>,
}

impl Dash {
    pub fn new() -> Self {
        Self {
            style: DashStyle::IN_OVERVIEW,
            picture: Cached::default(),
            label: Cached::default(),
            label_size: Size::default(),
            reveal: Animation::resting_at(1.0, REVEAL_DURATION, Easing::OutCubic),
            shown: None,
            is_called: false,
            own_pins: None,
        }
    }

    pub fn style(&self) -> DashStyle {
        self.style
    }

    /// Takes over what the user chose for the bar of another screen.
    pub fn follow(&mut self, other: &Dash) {
        self.style = other.style;
        self.own_pins.clone_from(&other.own_pins);
    }

    pub fn set_style(&mut self, style: DashStyle) {
        self.style = style;
    }

    pub fn set_pins(&mut self, own_pins: Option<Vec<String>>) {
        self.own_pins = own_pins;
    }

    /// Returns the installed applications that are always in the bar.
    pub fn pinned(&self, apps: &AppSystem) -> Vec<usize> {
        match &self.own_pins {
            Some(ids) => ids.iter().filter_map(|id| apps.position(id)).collect(),
            None => FAVORITES
                .iter()
                .filter_map(|ids| ids.iter().find_map(|id| apps.position(id)))
                .collect(),
        }
    }

    /// Draws every icon again after applications were installed or removed.
    pub fn forget_apps(&mut self) {
        self.picture = Cached::default();
    }

    pub fn is_animating(&self, now: Instant) -> bool {
        self.style.presence == Presence::AutoHidden && self.reveal.is_running(now)
    }

    /// Follows the pointer and returns whether it keeps a hidden bar in sight.
    pub fn pointer_moved(&mut self, position: Point, screen: Size) -> bool {
        let is_at_edge = match self.style.edge {
            Edge::Left => position.x < EDGE_DISTANCE,
            Edge::Right => position.x >= screen.width - EDGE_DISTANCE,
            Edge::Bottom => position.y >= screen.height - EDGE_DISTANCE,
        };
        let is_on_bar = self.shown.is_some_and(|bar| bar.contains(position));
        self.is_called = self.style.presence == Presence::AutoHidden && (is_at_edge || is_on_bar);
        self.is_called
    }

    /// Lets a hidden bar go once the pointer is elsewhere.
    pub fn pointer_left(&mut self) {
        self.is_called = false;
    }

    /// Returns how much of the bar is in sight, from 0 to 1.
    fn visible_share(&mut self, bar: Rect, context: &DashContext) -> f32 {
        match self.style.presence {
            Presence::InOverview => context.openness,
            Presence::Always => 1.0,
            Presence::AutoHidden => {
                let is_wanted = self.is_called
                    || !is_covered(bar.translated(context.corner.x, context.corner.y), context.compositor);
                self.reveal.animate_to(if is_wanted { 1.0 } else { 0.0 }, context.now);
                self.reveal.value(context.now).max(context.openness)
            }
        }
    }

    pub fn paint(&mut self, context: &DashContext, painter: &mut Painter, scene: &mut Scene) {
        let mut own = Scene::default();
        self.paint_here(context, painter, &mut own);
        scene.append(own.moved(context.corner));
    }

    /// Paints the bar as if its screen were the only one.
    fn paint_here(&mut self, context: &DashContext, painter: &mut Painter, scene: &mut Scene) {
        let style = self.style;
        let (items, separator) = dash_items(context, &self.pinned(context.apps));
        let layout = DashLayout::new(&style, (context.room, context.top), items.len(), separator);
        let share = self.visible_share(layout.bar, context);
        if share <= 0.0 {
            self.shown = None;
            return;
        }
        let distance = (1.0 - share) * (style.thickness + style.margin);
        let (x, y) = style.way_out();
        let bar = layout.bar.translated(x * distance, y * distance);
        self.shown = Some(bar);
        let is_in_bar = |target: &Target| matches!(target, Target::DashApp(_) | Target::ShowApps);
        let focused = context.compositor.focused_window();
        let focused = focused.and_then(|id| context.compositor.window(id));
        let content = DashContent {
            look: painter.look,
            style,
            focused: focused.and_then(|window| context.apps.of_window(&window.app_id())),
            hovered: context.hovered.filter(is_in_bar),
            is_grid_open: context.is_grid_open,
            is_in_overview: context.openness > 0.0,
            items,
            layout,
        };
        let targets: Vec<(Rect, Target)> = content
            .layout
            .tiles
            .iter()
            .map(|tile| tile.translated(bar.x, bar.y))
            .zip(
                content
                    .items
                    .iter()
                    .map(|item| Target::DashApp(item.app))
                    .chain([Target::ShowApps]),
            )
            .collect();
        let hovered = targets.iter().find(|(_, target)| content.hovered == Some(*target));
        if let Some((tile, target)) = hovered {
            self.paint_label(*tile, *target, context, painter, scene);
        }
        let texture = self
            .picture
            .get(content, |content| draw(content, context.apps, painter));
        let opacity = if style.presence == Presence::InOverview {
            share
        } else {
            1.0
        };
        scene.picture(&texture, bar, opacity);
        for (tile, target) in targets {
            scene.target(tile, target);
        }
        scene.target(bar, Target::Surface);
    }

    /// Shows the name of what the pointer is over next to the bar.
    fn paint_label(
        &mut self,
        tile: Rect,
        target: Target,
        context: &DashContext,
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        const GAP: f32 = 8.0;
        let name = match target {
            Target::DashApp(app) => context.apps.apps()[app].name.as_str(),
            _ => "Show Apps",
        };
        let mut size = self.label_size;
        let texture = self.label.get((painter.look, name.to_owned()), |(_, name)| {
            let (texture, new_size) = painter.label(name, LABEL_MAX_WIDTH);
            size = new_size;
            texture
        });
        self.label_size = size;
        let middle = tile.center();
        let center = match self.style.edge {
            Edge::Left => Point::new(tile.right() + GAP + size.width / 2.0, middle.y),
            Edge::Right => Point::new(tile.x - GAP - size.width / 2.0, middle.y),
            Edge::Bottom => Point::new(middle.x, tile.y - GAP - size.height / 2.0),
        };
        scene.picture(&texture, Rect::centered_at(center, size), 1.0);
    }
}

/// Returns whether a window in view needs the space of the bar.
fn is_covered(bar: Rect, compositor: &Compositor) -> bool {
    let active = compositor.workspaces().active();
    compositor
        .windows()
        .filter(|window| window.workspace() == active && !window.is_minimized())
        .any(|window| {
            let frame = to_rect(compositor.place_of(window));
            frame.x < bar.right() && bar.x < frame.right() && frame.y < bar.bottom() && bar.y < frame.bottom()
        })
}

/// Lists the favorites, then other running applications, and says where the second part starts.
fn dash_items(context: &DashContext, pinned: &[usize]) -> (Vec<DashItem>, Option<usize>) {
    let mut running: Vec<DashItem> = Vec::new();
    for window in context.compositor.windows() {
        let Some(app) = context.apps.of_window(&window.app_id()) else {
            continue;
        };
        match running.iter_mut().find(|item| item.app == app) {
            Some(item) => item.window_count += 1,
            None => running.push(DashItem { app, window_count: 1 }),
        }
    }
    let mut items: Vec<DashItem> = pinned
        .iter()
        .map(|app| {
            let known = running.iter().find(|item| item.app == *app);
            known.copied().unwrap_or(DashItem {
                app: *app,
                window_count: 0,
            })
        })
        .collect();
    let favorite_count = items.len();
    running.retain(|item| items.iter().all(|favorite| favorite.app != item.app));
    // An application keeps its place whichever of its windows was opened last.
    running.sort_by_key(|item| item.app);
    items.extend(running);
    let has_others = items.len() > favorite_count && favorite_count > 0;
    (items, has_others.then_some(favorite_count))
}

fn draw(content: &DashContent, apps: &AppSystem, painter: &mut Painter) -> Texture {
    const TILE_RADIUS_SHARE: f32 = 0.24;
    const BACKGROUND_MARGIN: f32 = 2.0;
    let DashContent { style, layout, .. } = content;
    let palette = painter.dark_palette();
    let size = layout.bar.size();
    let mut canvas = painter.canvas(size);
    if style.is_full_length {
        let color = if content.is_in_overview {
            OVERVIEW_COLOR
        } else {
            Color::BLACK
        };
        canvas.fill(Rect::from_size(size), color);
    } else {
        canvas.fill_rounded(Rect::from_size(size), style.radius, palette.control);
    }
    let square = layout.icon + TILE_MARGIN - BACKGROUND_MARGIN;
    let background = |tile: &Rect| Rect::centered_at(tile.center(), Size::new(square, square));
    let radius = square * TILE_RADIUS_SHARE;
    let is_dock = style.presence != Presence::InOverview;
    for (item, tile) in content.items.iter().zip(&layout.tiles) {
        if content.hovered == Some(Target::DashApp(item.app)) {
            canvas.fill_rounded(background(tile), radius, palette.control_hover);
        } else if is_dock && content.focused == Some(item.app) {
            canvas.fill_rounded(background(tile), radius, palette.control);
        }
        let icon = &apps.apps()[item.app].icon;
        let place = Rect::centered_at(tile.center(), Size::new(layout.icon, layout.icon));
        painter.icon(&mut canvas, &[icon, "application-x-executable"], place);
        let dots = item.window_count.min(if is_dock { MAX_DOTS } else { 1 });
        draw_dots(&mut canvas, *tile, dots, style.edge, palette.accent);
    }
    if let Some(center) = layout.separator {
        let line = if style.is_vertical() {
            Size::new(layout.icon, 1.0)
        } else {
            Size::new(1.0, layout.icon)
        };
        canvas.fill(Rect::centered_at(center, line), palette.control_hover);
    }
    if let Some(tile) = layout.tiles.last() {
        if content.is_grid_open || content.hovered == Some(Target::ShowApps) {
            canvas.fill_rounded(background(tile), radius, palette.control_hover);
        }
        draw_grid_symbol(&mut canvas, tile.center(), layout.icon, palette.text);
    }
    Texture::new(&canvas)
}

/// Draws one dot for each window, next to the edge of the screen.
fn draw_dots(canvas: &mut Canvas, tile: Rect, count: usize, edge: Edge, color: Color) {
    const RADIUS: f32 = 2.5;
    const DISTANCE: f32 = 8.0;
    const EDGE_MARGIN: f32 = 4.5;
    for index in 0..count {
        let along = (index as f32 - (count as f32 - 1.0) / 2.0) * DISTANCE;
        let center = tile.center();
        let dot = match edge {
            Edge::Left => Point::new(tile.x + EDGE_MARGIN, center.y + along),
            Edge::Right => Point::new(tile.right() - EDGE_MARGIN, center.y + along),
            Edge::Bottom => Point::new(center.x + along, tile.bottom() - EDGE_MARGIN),
        };
        canvas.fill_circle(dot, RADIUS, color);
    }
}

/// Draws three rows of three dots.
fn draw_grid_symbol(canvas: &mut Canvas, center: Point, icon: f32, color: Color) {
    const DISTANCE_SHARE: f32 = 0.2;
    const RADIUS_SHARE: f32 = 0.055;
    for row in -1..=1 {
        for column in -1..=1 {
            let distance = icon * DISTANCE_SHARE;
            let dot = Point::new(center.x + column as f32 * distance, center.y + row as f32 * distance);
            canvas.fill_circle(dot, icon * RADIUS_SHARE, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::PANEL_HEIGHT;

    const SCREEN: Size = Size::new(1600.0, 1000.0);

    fn style(place: DockPlace, is_full_length: bool) -> DashStyle {
        DashStyle::new(&Settings {
            dock_place: place,
            is_dock_full_length: is_full_length,
            ..Settings::default()
        })
    }

    fn is_inside(inner: Rect, outer: Rect) -> bool {
        inner.x >= outer.x && inner.y >= outer.y && inner.right() <= outer.right() && inner.bottom() <= outer.bottom()
    }

    #[test]
    fn tiles_leave_room_for_the_separator() {
        let layout = DashLayout::new(&DashStyle::IN_OVERVIEW, (SCREEN, PANEL_HEIGHT), 3, Some(2));
        assert_eq!(layout.tiles.len(), 4);
        assert_eq!(layout.tiles[1].right(), layout.tiles[2].x - SEPARATOR_LENGTH);
        assert_eq!(layout.tiles[2].right(), layout.tiles[3].x);
    }

    #[test]
    fn every_place_keeps_the_bar_below_the_panel_and_out_of_the_free_area() {
        let desktop = Rect::new(0.0, PANEL_HEIGHT, SCREEN.width, SCREEN.height - PANEL_HEIGHT);
        for place in [
            DockPlace::Left,
            DockPlace::Right,
            DockPlace::Bottom,
            DockPlace::OverviewOnly,
        ] {
            for is_full_length in [false, true] {
                let style = style(place, is_full_length);
                let bar = DashLayout::new(&style, (SCREEN, PANEL_HEIGHT), 6, None).bar;
                let free = style.free_area(SCREEN);
                assert!(is_inside(bar, desktop), "{place:?} {bar:?}");
                let is_apart = bar.right() <= free.x || bar.x >= free.right() || bar.y >= free.bottom();
                assert!(is_apart, "{place:?} {bar:?} {free:?}");
            }
        }
    }

    #[test]
    fn many_applications_still_fit() {
        for place in [DockPlace::Left, DockPlace::Bottom] {
            let layout = DashLayout::new(&style(place, false), (SCREEN, PANEL_HEIGHT), 30, Some(6));
            let whole = Rect::from_size(layout.bar.size());
            assert!(is_inside(layout.bar, Rect::from_size(SCREEN)));
            assert!(layout.tiles.iter().all(|tile| is_inside(*tile, whole)));
        }
    }

    #[test]
    fn a_full_bar_fills_its_side_with_the_button_at_the_end() {
        let layout = DashLayout::new(&style(DockPlace::Left, true), (SCREEN, PANEL_HEIGHT), 3, None);
        assert_eq!(layout.bar.height, SCREEN.height - PANEL_HEIGHT);
        let button = layout.tiles.last().expect("there is always a button");
        assert_eq!(button.bottom(), layout.bar.height - END_PADDING);
    }

    #[test]
    fn only_a_hidden_bar_is_called_from_the_edge() {
        let mut dash = Dash::new();
        let corner = Point::new(0.0, 500.0);
        dash.set_style(style(DockPlace::Left, true));
        assert!(!dash.pointer_moved(corner, SCREEN));
        dash.set_style(DashStyle {
            presence: Presence::AutoHidden,
            ..dash.style()
        });
        assert!(dash.pointer_moved(corner, SCREEN));
        assert!(!dash.pointer_moved(Point::new(300.0, 500.0), SCREEN));
    }
}
