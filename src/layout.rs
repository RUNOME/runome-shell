//! Where the parts of the overview are.

use rtk::{Point, Rect, Size};

use crate::dash::DashStyle;

pub const PANEL_HEIGHT: f32 = 32.0;
const EDGE_MARGIN: f32 = 12.0;
const GAP: f32 = 24.0;
const SEARCH_SIZE: Size = Size::new(320.0, 40.0);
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
    pub fn new(size: Size, dash: &DashStyle) -> Self {
        let screen = Rect::from_size(size);
        let free = dash.free_area(size);
        // A dash at the side leaves the lower edge of the screen to the windows.
        let bottom = free.bottom().min(size.height - EDGE_MARGIN);
        let search_center = Point::new(free.center().x, PANEL_HEIGHT + EDGE_MARGIN + SEARCH_SIZE.height / 2.0);
        let search = Rect::centered_at(search_center, SEARCH_SIZE);
        let top = search.bottom() + GAP;
        let middle = Rect::new(free.x, top, free.width, (bottom - GAP - top).max(1.0));
        let side_room = free.width * (1.0 - WORKSPACE_WIDTH_SHARE) / 2.0;
        let large_area = Rect::new(
            free.x + side_room,
            middle.y,
            free.width - side_room * 2.0,
            middle.height,
        );
        let small_area = Rect::new(free.x, top, free.width, size.height * SMALL_WORKSPACE_SHARE);
        let grid_top = small_area.bottom() + GAP;
        Self {
            screen,
            search,
            results: middle,
            grid: Rect::new(free.x, grid_top, free.width, (bottom - EDGE_MARGIN - grid_top).max(1.0)),
            large: fitted(size, large_area),
            small: fitted(size, small_area),
        }
    }

    /// Returns where a workspace is, counted from the one in view.
    pub fn workspace(&self, offset: f32, stage: f32) -> Rect {
        let rect = self.screen.interpolate(&self.large, stage.min(stage::WINDOWS));
        rect.translated(offset * (rect.width + WORKSPACE_SPACING), 0.0)
    }

    /// Returns where a workspace is in the row above the applications, which shows all of them.
    pub fn workspace_in_row(&self, index: usize, count: usize) -> Rect {
        let step = self.small.width + WORKSPACE_SPACING;
        let row_width = step * count as f32 - WORKSPACE_SPACING;
        // A long row gets smaller as a whole, with its gaps.
        let factor = (self.grid.width / row_width).min(1.0);
        let center = self.small.center();
        let x = center.x + (index as f32 * step - row_width / 2.0) * factor;
        let height = self.small.height * factor;
        Rect::new(x, center.y - height / 2.0, self.small.width * factor, height)
    }
}

/// Moves a rectangle on a screen onto a smaller picture of that screen.
pub fn on_picture(rect: Rect, screen: Rect, picture: Rect) -> Rect {
    let factor = picture.width / screen.width;
    Rect::new(
        picture.x + (rect.x - screen.x) * factor,
        picture.y + (rect.y - screen.y) * factor,
        rect.width * factor,
        rect.height * factor,
    )
}

/// Returns where a screen without the panel shows its windows while the overview is open.
pub fn picture_elsewhere(screen: Rect, free: Rect) -> Rect {
    fitted(screen.size(), free.inset(GAP * 2.0)).translated(screen.x, screen.y)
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
        let layout = OverviewLayout::new(SCREEN, &DashStyle::IN_OVERVIEW);
        assert_eq!(layout.workspace(0.0, stage::DESKTOP), layout.screen);
    }

    #[test]
    fn parts_do_not_overlap() {
        for size in [SCREEN, Size::new(1280.0, 720.0), Size::new(1024.0, 600.0)] {
            let layout = OverviewLayout::new(size, &DashStyle::IN_OVERVIEW);
            let free = DashStyle::IN_OVERVIEW.free_area(size);
            let windows = layout.workspace(0.0, stage::WINDOWS);
            assert!(windows.y >= layout.search.bottom() && windows.bottom() <= free.bottom());
            for count in [1, 2, 9, 100] {
                let [first, last] = [0, count - 1].map(|index| layout.workspace_in_row(index, count));
                assert!(first.y >= layout.search.bottom() && first.bottom() <= layout.grid.y);
                assert!(first.x >= free.x - 1.0 && last.right() <= free.right() + 1.0);
            }
            assert!(layout.grid.bottom() <= free.bottom());
        }
    }

    #[test]
    fn windows_of_another_screen_stay_on_it() {
        let screen = Rect::new(SCREEN.width, 0.0, 1280.0, 800.0);
        let picture = picture_elsewhere(screen, DashStyle::IN_OVERVIEW.free_area(screen.size()));
        let window = Rect::new(screen.x, 0.0, screen.width, screen.height);
        assert_eq!(on_picture(window, screen, picture), picture);
        assert!(picture.x > screen.x && picture.right() < screen.right());
    }

    #[test]
    fn neighbors_stay_in_sight() {
        let layout = OverviewLayout::new(SCREEN, &DashStyle::IN_OVERVIEW);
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
