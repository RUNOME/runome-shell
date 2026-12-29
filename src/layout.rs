//! Where the parts of the overview are.

use rtk::{Point, Rect, Size};

pub const PANEL_HEIGHT: f32 = 32.0;
const EDGE_MARGIN: f32 = 12.0;
const GAP: f32 = 24.0;
const SEARCH_SIZE: Size = Size::new(320.0, 40.0);
const DASH_HEIGHT: f32 = 88.0;
/// Share of the width a workspace may take, so its neighbors stay in sight.
const WORKSPACE_WIDTH_SHARE: f32 = 0.86;
/// Share of the screen height a workspace takes above the application grid.
const SMALL_WORKSPACE_SHARE: f32 = 0.16;
const WORKSPACE_SPACING: f32 = 32.0;

/// How far the overview is open, where 0 is the desktop, 1 shows the windows and 2 the applications.
pub mod stage {
    pub const DESKTOP: f32 = 0.0;
    pub const WINDOWS: f32 = 1.0;
    pub const APPS: f32 = 2.0;
}

#[derive(Clone, Copy, Debug)]
pub struct OverviewLayout {
    pub screen: Rect,
    pub search: Rect,
    pub dash: Rect,
    /// Space for search results.
    pub results: Rect,
    pub grid: Rect,
    large: Rect,
    small: Rect,
}

/// Returns an area of the desktop in the units the shell draws in.
pub fn to_rect(frame: rmutter::Rectangle<i32, rmutter::Logical>) -> Rect {
    Rect::new(
        frame.loc.x as f32,
        frame.loc.y as f32,
        frame.size.w as f32,
        frame.size.h as f32,
    )
}

/// Fits the shape of the screen into an area.
fn fitted(screen: Size, area: Rect) -> Rect {
    let factor = (area.width / screen.width).min(area.height / screen.height);
    Rect::centered_at(area.center(), Size::new(screen.width * factor, screen.height * factor))
}

impl OverviewLayout {
    pub fn new(size: Size) -> Self {
        let screen = Rect::from_size(size);
        let search_center = Point::new(size.width / 2.0, PANEL_HEIGHT + EDGE_MARGIN + SEARCH_SIZE.height / 2.0);
        let search = Rect::centered_at(search_center, SEARCH_SIZE);
        let dash = Rect::new(0.0, size.height - EDGE_MARGIN - DASH_HEIGHT, size.width, DASH_HEIGHT);
        let top = search.bottom() + GAP;
        let middle = Rect::new(0.0, top, size.width, (dash.y - GAP - top).max(1.0));
        let side_room = size.width * (1.0 - WORKSPACE_WIDTH_SHARE) / 2.0;
        let large_area = Rect::new(side_room, middle.y, size.width - side_room * 2.0, middle.height);
        let small_area = Rect::new(0.0, top, size.width, size.height * SMALL_WORKSPACE_SHARE);
        let grid_top = small_area.bottom() + GAP;
        Self {
            screen,
            search,
            dash,
            results: middle,
            grid: Rect::new(0.0, grid_top, size.width, (dash.y - EDGE_MARGIN - grid_top).max(1.0)),
            large: fitted(size, large_area),
            small: fitted(size, small_area),
        }
    }

    /// Returns where a workspace is, counted from the one in view.
    pub fn workspace(&self, offset: f32, stage: f32) -> Rect {
        let rect = if stage <= stage::WINDOWS {
            self.screen.interpolate(&self.large, stage)
        } else {
            self.large.interpolate(&self.small, stage - stage::WINDOWS)
        };
        rect.translated(offset * (rect.width + WORKSPACE_SPACING), 0.0)
    }

    /// Moves a rectangle on the desktop onto the picture of its workspace.
    pub fn on_workspace(&self, rect: Rect, workspace: Rect) -> Rect {
        let factor = workspace.width / self.screen.width;
        Rect::new(
            workspace.x + rect.x * factor,
            workspace.y + rect.y * factor,
            rect.width * factor,
            rect.height * factor,
        )
    }
}

/// Columns, rows and tile size of the application grid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub columns: usize,
    pub rows: usize,
    area: Rect,
    tile: Size,
}

impl Grid {
    const MAX_COLUMNS: usize = 8;
    const MAX_ROWS: usize = 3;
    const TILE_MARGIN: f32 = 24.0;

    /// Fits as many tiles as sensible and spreads them over the area.
    pub fn new(area: Rect, tile: Size) -> Self {
        let fit = |room: f32, length: f32, most: usize| ((room / length) as usize).clamp(1, most);
        let columns = fit(
            area.width - EDGE_MARGIN * 2.0,
            tile.width + Self::TILE_MARGIN,
            Self::MAX_COLUMNS,
        );
        let rows = fit(area.height, tile.height, Self::MAX_ROWS);
        let width = columns as f32 * (tile.width + Self::TILE_MARGIN);
        let area = Rect::centered_at(area.center(), Size::new(width, area.height));
        Self {
            columns,
            rows,
            area,
            tile,
        }
    }

    pub fn page_size(&self) -> usize {
        self.columns * self.rows
    }

    pub fn page_count(&self, items: usize) -> usize {
        items.div_ceil(self.page_size()).max(1)
    }

    /// Returns the tile at a place on the page.
    pub fn tile(&self, place: usize) -> Rect {
        let (column, row) = (place % self.columns, place / self.columns);
        let cell = Size::new(
            self.area.width / self.columns as f32,
            self.area.height / self.rows as f32,
        );
        let center = Point::new(
            self.area.x + (column as f32 + 0.5) * cell.width,
            self.area.y + (row as f32 + 0.5) * cell.height,
        );
        Rect::centered_at(center, self.tile)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Size = Size::new(1600.0, 1000.0);

    #[test]
    fn a_closed_overview_fills_the_screen() {
        let layout = OverviewLayout::new(SCREEN);
        assert_eq!(layout.workspace(0.0, stage::DESKTOP), layout.screen);
    }

    #[test]
    fn parts_do_not_overlap() {
        for size in [SCREEN, Size::new(1280.0, 720.0), Size::new(1024.0, 600.0)] {
            let layout = OverviewLayout::new(size);
            let windows = layout.workspace(0.0, stage::WINDOWS);
            let small = layout.workspace(0.0, stage::APPS);
            assert!(windows.y >= layout.search.bottom() && windows.bottom() <= layout.dash.y);
            assert!(small.y >= layout.search.bottom() && small.bottom() <= layout.grid.y);
            assert!(layout.grid.bottom() <= layout.dash.y);
        }
    }

    #[test]
    fn neighbors_stay_in_sight() {
        let layout = OverviewLayout::new(SCREEN);
        assert!(layout.workspace(1.0, stage::WINDOWS).x < SCREEN.width);
    }

    #[test]
    fn tiles_stay_inside_the_grid() {
        let area = Rect::new(0.0, 100.0, 1600.0, 500.0);
        let grid = Grid::new(area, Size::new(120.0, 130.0));
        assert_eq!((grid.columns, grid.rows), (8, 3));
        let last = grid.tile(grid.page_size() - 1);
        assert!(last.right() <= area.right() && last.bottom() <= area.bottom());
        assert_eq!(grid.page_count(25), 2);
        assert_eq!(grid.page_count(0), 1);
    }
}
