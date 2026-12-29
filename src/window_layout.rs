//! Arranges window previews in the overview.

use rtk::{Rect, Size};

/// Previews are never shown larger than this share of the window.
const MAX_SCALE: f32 = 0.95;
const SPACING_PX: f32 = 28.0;

/// Windows in one row, as positions in the input.
type Row = Vec<usize>;

/// Splits windows into rows of similar width, top windows first.
fn split_rows(windows: &[Rect], count: usize) -> Vec<Row> {
    let mut order: Vec<usize> = (0..windows.len()).collect();
    order.sort_by(|a, b| windows[*a].center().y.total_cmp(&windows[*b].center().y));
    let total: f32 = windows.iter().map(|window| window.width).sum();
    let wanted = total / count as f32;
    let mut rows: Vec<Row> = vec![Vec::new()];
    let mut width = 0.0;
    for (place, index) in order.iter().enumerate() {
        let rows_left = count - rows.len();
        let windows_left = order.len() - place;
        let is_full = width + windows[*index].width / 2.0 > wanted;
        let row_is_empty = rows.last().is_none_or(Vec::is_empty);
        if rows_left > 0 && !row_is_empty && (is_full || windows_left <= rows_left) {
            rows.push(Vec::new());
            width = 0.0;
        }
        width += windows[*index].width;
        if let Some(row) = rows.last_mut() {
            row.push(*index);
        }
    }
    for row in &mut rows {
        row.sort_by(|a, b| windows[*a].center().x.total_cmp(&windows[*b].center().x));
    }
    rows
}

fn row_size(windows: &[Rect], row: &Row) -> Size {
    let width = row.iter().map(|index| windows[*index].width).sum();
    let height = row.iter().map(|index| windows[*index].height).fold(0.0, f32::max);
    Size::new(width, height)
}

/// Returns the scale at which rows fit into an area, leaving room between previews.
fn fitting_scale(windows: &[Rect], rows: &[Row], area: Size) -> f32 {
    let height: f32 = rows.iter().map(|row| row_size(windows, row).height).sum();
    let free_height = area.height - SPACING_PX * (rows.len() - 1) as f32;
    let widths = rows.iter().map(|row| {
        let free_width = area.width - SPACING_PX * (row.len() - 1) as f32;
        free_width / row_size(windows, row).width.max(1.0)
    });
    widths
        .fold(free_height / height.max(1.0), f32::min)
        .clamp(0.0, MAX_SCALE)
}

/// Returns a place for every window, all at the same scale, in the order of the input.
pub fn arrange(windows: &[Rect], area: Rect) -> Vec<Rect> {
    if windows.is_empty() {
        return Vec::new();
    }
    let candidates = (1..=windows.len()).map(|count| {
        let rows = split_rows(windows, count);
        (fitting_scale(windows, &rows, area.size()), rows)
    });
    let Some((scale, rows)) = candidates.reduce(|best, next| if next.0 > best.0 { next } else { best }) else {
        return Vec::new();
    };
    let heights: f32 = rows.iter().map(|row| row_size(windows, row).height * scale).sum();
    let mut y = area.center().y - (heights + SPACING_PX * (rows.len() - 1) as f32) / 2.0;
    let mut places = vec![Rect::default(); windows.len()];
    for row in &rows {
        let size = row_size(windows, row);
        let height = size.height * scale;
        let mut x = area.center().x - (size.width * scale + SPACING_PX * (row.len() - 1) as f32) / 2.0;
        for index in row {
            let (width, own_height) = (windows[*index].width * scale, windows[*index].height * scale);
            places[*index] = Rect::new(x, y + (height - own_height) / 2.0, width, own_height);
            x += width + SPACING_PX;
        }
        y += height + SPACING_PX;
    }
    places
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect::new(100.0, 50.0, 1000.0, 600.0);

    fn overlaps(a: &Rect, b: &Rect) -> bool {
        a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
    }

    #[test]
    fn a_small_window_is_never_enlarged() {
        let places = arrange(&[Rect::new(0.0, 0.0, 200.0, 100.0)], AREA);
        assert_eq!(places[0].width, 200.0 * MAX_SCALE);
        assert_eq!(places[0].center(), AREA.center());
    }

    #[test]
    fn previews_stay_inside_and_apart() {
        const TOLERANCE_PX: f32 = 0.5;
        for count in 1..=12 {
            let windows: Vec<Rect> = (0..count)
                .map(|index| {
                    let step = index as f32;
                    Rect::new(step * 60.0, step * 30.0, 500.0 + step * 40.0, 400.0 - step * 15.0)
                })
                .collect();
            let places = arrange(&windows, AREA);
            for (index, place) in places.iter().enumerate() {
                assert!(place.x >= AREA.x - TOLERANCE_PX && place.right() <= AREA.right() + TOLERANCE_PX);
                assert!(place.y >= AREA.y - TOLERANCE_PX && place.bottom() <= AREA.bottom() + TOLERANCE_PX);
                assert!(places[index + 1..].iter().all(|other| !overlaps(place, other)));
            }
        }
    }

    #[test]
    fn windows_keep_their_left_to_right_order() {
        let right = Rect::new(800.0, 0.0, 400.0, 400.0);
        let left = Rect::new(0.0, 0.0, 400.0, 400.0);
        let places = arrange(&[right, left], AREA);
        assert!(places[1].x < places[0].x);
    }
}
