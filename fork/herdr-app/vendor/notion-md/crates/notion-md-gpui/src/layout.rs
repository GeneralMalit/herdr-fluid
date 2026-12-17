//! Geometry helpers for GPUI `TextLayout`, adapted from the feasibility spike.
//! Coordinates are window-space pixels; indices are UTF-8 byte offsets into a
//! single block's display text.

use std::sync::Arc;

use gpui::{point, px, size, Bounds, Pixels, Point, TextLayout, WrappedLineLayout};
use unicode_segmentation::UnicodeSegmentation;

pub struct Row {
    pub start: usize,
    pub end: usize,
    pub last: bool,
    pub origin: Point<Pixels>,
    pub paragraph: Arc<WrappedLineLayout>,
    pub paragraph_start: usize,
}

impl Row {
    fn contains_caret(&self, index: usize) -> bool {
        self.start <= index
            && (index < self.end
                || (self.start == self.end && index == self.start)
                || (self.last && index == self.end))
    }

    fn x_at(&self, index: usize, line_height: Pixels) -> Pixels {
        if index == self.start {
            return self.origin.x;
        }
        let local = self
            .paragraph
            .position_for_index(index - self.paragraph_start, line_height);
        self.origin.x + local.map_or(Pixels::ZERO, |p| p.x)
    }
}

pub fn visual_rows(layout: &TextLayout, text: &str) -> Vec<Row> {
    let mut rows = Vec::new();
    visual_rows_into(layout, text, &mut rows);
    rows
}

/// Fill `rows` with the wrapped visual rows for `layout`, reusing the
/// allocation across calls (selection overlays paint many blocks per frame).
pub fn visual_rows_into(layout: &TextLayout, text: &str, rows: &mut Vec<Row>) {
    rows.clear();
    let line_height = layout.line_height();
    let origin = layout.bounds().origin;
    let mut paragraph_start = 0usize;
    let mut top = origin.y;
    for (paragraph, paragraph_text) in layout.line_layouts().iter().zip(text.split('\n')) {
        let count = (paragraph.size(line_height).height / line_height)
            .round()
            .max(1.0) as usize;
        for row in 0..count {
            let mid_y = line_height * (row as f32 + 0.5);
            let mut start = paragraph_start
                + paragraph
                    .index_for_position(point(px(0.), mid_y), line_height)
                    .unwrap_or_else(|index| index);
            let mut end = paragraph_start
                + paragraph
                    .index_for_position(point(px(1.0e9), mid_y), line_height)
                    .unwrap_or_else(|index| index);
            // A line made only of zero-width glyphs (the U+200B placeholder of
            // an empty block) has width 0, so GPUI resolves both x=0 and
            // x=infinity to the end boundary. Keep the line's content range
            // instead, otherwise a caret at column 0 belongs to no row and is
            // never painted.
            if count == 1 && start == end && !paragraph_text.is_empty() {
                start = paragraph_start;
                end = paragraph_start + paragraph_text.len();
            }
            rows.push(Row {
                start,
                end,
                last: row + 1 == count,
                origin: point(origin.x, top + line_height * row as f32),
                paragraph: paragraph.clone(),
                paragraph_start,
            });
        }
        top += line_height * count as f32;
        paragraph_start += paragraph_text.len() + 1;
    }
}

pub fn caret_bounds(
    layout: &TextLayout,
    text: &str,
    byte_index: usize,
    line_height: Pixels,
) -> Option<Bounds<Pixels>> {
    let rows = visual_rows(layout, text);
    let index = byte_index.min(text.len());
    let row = rows.iter().find(|row| row.contains_caret(index))?;
    let origin = point(row.x_at(index, line_height), row.origin.y);
    Some(Bounds::new(origin, size(px(2.), line_height)))
}

pub fn selection_rects(
    layout: &TextLayout,
    text: &str,
    start: usize,
    end: usize,
    line_height: Pixels,
) -> Vec<Bounds<Pixels>> {
    let mut rects = Vec::new();
    selection_rects_into(layout, text, start, end, line_height, &mut rects);
    rects
}

/// Append selection highlight rectangles for `[start, end)` to `rects`.
pub fn selection_rects_into(
    layout: &TextLayout,
    text: &str,
    start: usize,
    end: usize,
    line_height: Pixels,
    rects: &mut Vec<Bounds<Pixels>>,
) {
    if end <= start {
        return;
    }
    let rows = visual_rows(layout, text);
    selection_rects_from_rows(&rows, start, end, line_height, rects);
}

/// Append selection highlight rectangles using already-computed visual rows.
pub fn selection_rects_from_rows(
    rows: &[Row],
    start: usize,
    end: usize,
    line_height: Pixels,
    rects: &mut Vec<Bounds<Pixels>>,
) {
    if end <= start {
        return;
    }
    for row in rows {
        let lo = start.max(row.start);
        let hi = end.min(row.end);
        if lo < hi {
            let x0 = row.x_at(lo, line_height);
            let x1 = row.x_at(hi, line_height);
            rects.push(Bounds::new(
                point(x0, row.origin.y),
                size((x1 - x0).max(px(1.)), line_height),
            ));
        }
    }
}

/// Hit-test a window-space point against a block layout, returning a display
/// byte index. Returns None when the point is outside the layout bounds.
pub fn hit_index(layout: &TextLayout, text: &str, position: Point<Pixels>) -> Option<usize> {
    let bounds = layout.bounds();
    if bounds.size.width <= px(0.) || bounds.size.height <= px(0.) {
        // Empty layout: accept points inside a small horizontal band at origin.
        if (position.y - bounds.origin.y).abs() > px(12.) {
            return None;
        }
        return Some(0);
    }
    let top = bounds.origin.y;
    let bottom = bounds.origin.y + bounds.size.height;
    // The whole text column is clickable, including the blank space to the
    // right of short lines. `index_for_position` clamps horizontally to the
    // nearest character, so no x bounds check is needed here.
    if position.y < top || position.y >= bottom {
        return None;
    }
    let clamped_x = position
        .x
        .clamp(bounds.origin.x, bounds.origin.x + bounds.size.width);
    let position = point(clamped_x, position.y);
    let index = layout
        .index_for_position(position)
        .unwrap_or_else(|index| index);
    let line_height = layout.line_height();
    let rows = visual_rows(layout, text);
    let row = rows
        .iter()
        .find(|row| row.origin.y <= position.y && position.y < row.origin.y + line_height);
    let index = match row {
        Some(row) if index == row.end && !row.last => prev_boundary(text, index),
        _ => index,
    };
    Some(index.min(text.len()))
}

pub fn prev_boundary(text: &str, index: usize) -> usize {
    let index = index.min(text.len());
    let mut start = index;
    while start > 0 && !text.is_char_boundary(start) {
        start -= 1;
    }
    text[..start]
        .grapheme_indices(true)
        .next_back()
        .map_or(0, |(i, _)| i)
}

pub fn next_boundary(text: &str, index: usize) -> usize {
    let index = index.min(text.len());
    let mut start = index;
    while start < text.len() && !text.is_char_boundary(start) {
        start += 1;
    }
    text[start..]
        .grapheme_indices(true)
        .nth(1)
        .map_or(text.len(), |(i, _)| start + i)
}
