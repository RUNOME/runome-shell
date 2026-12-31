//! Draws what applications found, with one card for each application.

use rmutter::Texture;
use rtk::{Rect, Size, TextStyle, Weight, apps::AppSystem};

use super::{Answer, ResultIcon, SearchResult, link::MAX_ROWS};
use crate::{
    painter::{Cached, Look, Painter, SMALL_TEXT_SIZE, TEXT_SIZE},
    scene::Scene,
    targets::Target,
};

const CARD_RADIUS: f32 = 16.0;
const CARD_PADDING: f32 = 10.0;
const CARD_SPACING: f32 = 12.0;
const MAX_WIDTH: f32 = 900.0;
/// The part at the left with the application.
const HEAD_WIDTH: f32 = 210.0;
const HEAD_HEIGHT: f32 = 48.0;
const HEAD_ICON_SIZE: f32 = 32.0;
const ROW_HEIGHT: f32 = 40.0;
const ROW_RADIUS: f32 = 10.0;
const ROW_ICON_SIZE: f32 = 24.0;
const GAP: f32 = 10.0;

/// Everything a card shows.
#[derive(Clone, PartialEq)]
struct CardContent {
    look: Look,
    width: u32,
    name: String,
    icon: String,
    answer: Answer,
    rows: usize,
    /// The marked row, where the part with the application comes after the results.
    marked: Option<usize>,
}

/// The cards of a search from the top to the bottom.
#[derive(Default)]
pub struct ResultCards {
    cards: Vec<Cached<CardContent>>,
}

fn card_height(rows: usize) -> f32 {
    HEAD_HEIGHT.max(rows as f32 * ROW_HEIGHT) + CARD_PADDING * 2.0
}

/// Shortens the longest cards until all fit, and leaves out the last ones when even that is not enough.
fn fitting_rows(counts: impl Iterator<Item = usize>, height: f32) -> Vec<usize> {
    let mut rows: Vec<usize> = counts.map(|count| count.min(MAX_ROWS)).collect();
    let needed = |rows: &[usize]| rows.iter().map(|rows| card_height(*rows) + CARD_SPACING).sum::<f32>() - CARD_SPACING;
    while !rows.is_empty() && needed(&rows) > height {
        match rows
            .iter_mut()
            .rev()
            .max_by_key(|rows| **rows)
            .filter(|rows| **rows > 1)
        {
            Some(longest) => *longest -= 1,
            None => {
                rows.pop();
            }
        }
    }
    rows
}

fn draw_icon(icon: &ResultIcon, app_icon: &str, canvas: &mut rtk::Canvas, rect: Rect, painter: &mut Painter) {
    let color = painter.dark_palette().text;
    match icon {
        ResultIcon::Picture(picture) => canvas.draw_picture(picture, rect),
        ResultIcon::Named(names) => {
            let mut names = names.clone();
            names.push(app_icon.to_owned());
            painter.first_symbol(canvas, &names, rect, color);
        }
    }
}

/// Draws the application at the left and how many results have no place.
fn draw_head(content: &CardContent, canvas: &mut rtk::Canvas, painter: &mut Painter) {
    let palette = painter.dark_palette();
    let area = Rect::new(CARD_PADDING, CARD_PADDING, HEAD_WIDTH - CARD_PADDING * 2.0, HEAD_HEIGHT);
    if content.marked == Some(content.rows) {
        canvas.fill_rounded(area, ROW_RADIUS, palette.control_hover);
    }
    let icon_y = area.center().y - HEAD_ICON_SIZE / 2.0;
    let icon = Rect::new(area.x + GAP, icon_y, HEAD_ICON_SIZE, HEAD_ICON_SIZE);
    painter.icon(canvas, &[&content.icon, "application-x-executable"], icon);
    let x = icon.right() + GAP;
    let hidden = content.answer.more + content.answer.results.len() - content.rows;
    let line_height = if hidden > 0 { HEAD_HEIGHT / 2.0 } else { HEAD_HEIGHT };
    let line = Rect::new(x, area.y, area.right() - x, line_height);
    let name = TextStyle::new(TEXT_SIZE, palette.text).weight(Weight::Bold);
    painter.text.draw(canvas, &content.name, line, name);
    if hidden > 0 {
        let note = TextStyle::new(SMALL_TEXT_SIZE, palette.dim_text);
        let below = line.translated(0.0, line_height);
        painter.text.draw(canvas, &format!("{hidden} more"), below, note);
    }
}

fn draw_row(result: &SearchResult, app_icon: &str, row: Rect, canvas: &mut rtk::Canvas, painter: &mut Painter) {
    /// How much of a row the title may take when there is a description.
    const TITLE_SHARE: f32 = 0.6;
    let palette = painter.dark_palette();
    let icon_y = row.center().y - ROW_ICON_SIZE / 2.0;
    let icon = Rect::new(row.x + GAP, icon_y, ROW_ICON_SIZE, ROW_ICON_SIZE);
    draw_icon(&result.icon, app_icon, canvas, icon, painter);
    let x = icon.right() + GAP;
    let room = row.right() - GAP - x;
    let title = TextStyle::new(TEXT_SIZE, palette.text);
    let share = if result.text.is_empty() { 1.0 } else { TITLE_SHARE };
    let width = painter.text.measure(&result.title, title).width.min(room * share);
    painter
        .text
        .draw(canvas, &result.title, Rect::new(x, row.y, width, row.height), title);
    let text_x = x + width + GAP;
    let rest = Rect::new(text_x, row.y, (row.right() - GAP - text_x).max(0.0), row.height);
    painter
        .text
        .draw(canvas, &result.text, rest, TextStyle::new(TEXT_SIZE, palette.dim_text));
}

/// Returns where a result is inside of a card with some rows, which are level with the application when they are few.
fn row_area(number: usize, rows: usize, width: f32) -> Rect {
    let free = (HEAD_HEIGHT - rows as f32 * ROW_HEIGHT).max(0.0);
    let y = CARD_PADDING + free / 2.0 + number as f32 * ROW_HEIGHT;
    Rect::new(HEAD_WIDTH, y, width - HEAD_WIDTH - CARD_PADDING, ROW_HEIGHT)
}

fn draw_card(content: &CardContent, size: Size, painter: &mut Painter) -> Texture {
    let mut canvas = painter.canvas(size);
    let palette = painter.dark_palette();
    canvas.fill_rounded(Rect::from_size(size), CARD_RADIUS, palette.control);
    draw_head(content, &mut canvas, painter);
    for (number, result) in content.answer.results.iter().take(content.rows).enumerate() {
        let row = row_area(number, content.rows, size.width);
        if content.marked == Some(number) {
            canvas.fill_rounded(row, ROW_RADIUS, palette.control_hover);
        }
        draw_row(result, &content.icon, row, &mut canvas, painter);
    }
    Texture::new(&canvas)
}

impl ResultCards {
    /// Draws the cards below each other in an area.
    pub fn paint(
        &mut self,
        answers: &[&Answer],
        area: Rect,
        (marked, apps): (Option<Target>, &AppSystem),
        painter: &mut Painter,
        scene: &mut Scene,
    ) {
        let width = area.width.min(MAX_WIDTH).round();
        let rows = fitting_rows(answers.iter().map(|answer| answer.results.len()), area.height);
        let x = (area.center().x - width / 2.0).round();
        let mut y = area.y;
        self.cards.resize_with(rows.len(), Cached::default);
        for (number, ((answer, rows), card)) in answers.iter().zip(rows).zip(&mut self.cards).enumerate() {
            let app = apps.position(&answer.provider.app).map(|app| &apps.apps()[app]);
            let content = CardContent {
                look: painter.look,
                width: width as u32,
                name: app.map(|app| app.name.clone()).unwrap_or_default(),
                icon: app.map(|app| app.icon.clone()).unwrap_or_default(),
                answer: Answer::clone(answer),
                rows,
                marked: match marked {
                    Some(Target::SearchResult { answer, result }) if answer == number => Some(result),
                    Some(Target::SearchApp(answer)) if answer == number => Some(rows),
                    _ => None,
                },
            };
            let size = Size::new(width, card_height(rows));
            let texture = card.get(content, |content| draw_card(content, size, painter));
            scene.picture(&texture, Rect::new(x, y, size.width, size.height), 1.0);
            for result in 0..rows {
                let place = row_area(result, rows, width).translated(x, y);
                scene.target(place, Target::SearchResult { answer: number, result });
            }
            let head = Rect::new(x, y, HEAD_WIDTH, size.height);
            scene.target(head, Target::SearchApp(number));
            y += size.height + CARD_SPACING;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_cards_get_shorter_before_others_go() {
        let room = |cards: &[usize]| cards.iter().map(|rows| card_height(*rows) + CARD_SPACING).sum::<f32>();
        let fit = |counts: &[usize], height: f32| fitting_rows(counts.iter().copied(), height);
        assert_eq!(fit(&[9, 2], 2000.0), [5, 2]);
        assert_eq!(fit(&[5, 2], room(&[3, 2])), [3, 2]);
        assert_eq!(fit(&[5, 5], room(&[1, 1])), [1, 1]);
        assert_eq!(fit(&[5, 5], room(&[1])), [1]);
        assert!(fit(&[5], 1.0).is_empty());
    }
}
