//! Positions in the editor when long lines wrap. Where a line breaks is up to the
//! browser, so these are measured on the line layer (one element per line, laid
//! out like the textarea) instead of calculated as in `layout`.
//!
//! With wrapping off the line elements hold no text, but still have the right
//! place and height, so `position_of` gives the right `y` either way.

use leptos::prelude::document;
use web_sys::Element;

use super::layout::{Hit, Metrics, lines};

/// Where a character was laid out, in content coordinates.
struct CharBox {
    /// Screen row within its line, from zero.
    row: usize,
    left: f64,
    right: f64,
}

/// Finds the character at content coordinates `(x, y)`, like `layout::locate`.
pub fn locate(layer: &Element, text: &str, x: f64, y: f64, m: &Metrics) -> Option<Hit> {
    let elements = layer.children();
    let layer_top = layer.get_bounding_client_rect().top();
    let index = partition_point(elements.length() as usize, |i| {
        elements
            .item(i as u32)
            .is_some_and(|line| line.get_bounding_client_rect().top() - layer_top <= y)
    })
    .checked_sub(1)?;
    let element = elements.item(index as u32)?;
    let row = ((y - top_in(layer, &element)) / m.line_height) as usize;

    let (start, line) = lines(text).nth(index)?;
    let mut units = 0;
    let chars: Vec<(usize, char, u32)> = line
        .char_indices()
        .map(|(byte, c)| {
            let at = units;
            units += c.len_utf16() as u32;
            (byte, c, at)
        })
        .collect();
    let box_of = |i: usize| {
        let (_, c, at) = chars[i];
        char_box(layer, &element, at, c.len_utf16() as u32, m)
    };

    let i = partition_point(chars.len(), |i| {
        box_of(i).is_some_and(|b| (b.row, b.right) <= (row, x))
    });
    let (byte, c, _) = *chars.get(i)?;
    let found = box_of(i)?;
    (found.row == row && found.left <= x).then(|| Hit {
        offset: start + byte,
        line: index,
        is_whitespace: c.is_whitespace(),
    })
}

/// Content coordinates of the top-left corner of the character at byte `offset`,
/// like `layout::position_of`.
pub fn position_of(layer: &Element, text: &str, offset: usize, m: &Metrics) -> Option<(f64, f64)> {
    let (index, (start, line)) = lines(text)
        .enumerate()
        .take_while(|(_, (start, _))| *start <= offset)
        .last()?;
    let element = layer.children().item(index as u32)?;
    let top = top_in(layer, &element);

    let mut at = 0;
    let mut previous = None;
    for (byte, c) in line.char_indices() {
        let len = c.len_utf16() as u32;
        if start + byte >= offset {
            previous = None;
            if let Some(b) = char_box(layer, &element, at, len, m) {
                return Some((b.left, top + b.row as f64 * m.line_height));
            }
            break;
        }
        previous = Some((at, len));
        at += len;
    }
    // Past the last character: right after it.
    let end = previous.and_then(|(at, len)| char_box(layer, &element, at, len, m));
    Some(end.map_or((m.pad_x, top), |b| {
        (b.right, top + b.row as f64 * m.line_height)
    }))
}

fn top_in(layer: &Element, line: &Element) -> f64 {
    line.get_bounding_client_rect().top() - layer.get_bounding_client_rect().top()
}

/// Measures the character `len` UTF-16 units long at `at` in a line element.
fn char_box(layer: &Element, line: &Element, at: u32, len: u32, m: &Metrics) -> Option<CharBox> {
    let text = line.first_child()?;
    let range = document().create_range().ok()?;
    range.set_start(&text, at).ok()?;
    range.set_end(&text, at + len).ok()?;
    // Some browsers put an empty box at the end of the row before a break first.
    let rects = range.get_client_rects()?;
    let rect = rects.item(rects.length().checked_sub(1)?)?;

    let middle = (rect.top() + rect.bottom()) / 2.0 - line.get_bounding_client_rect().top();
    let layer_left = layer.get_bounding_client_rect().left();
    Some(CharBox {
        row: (middle / m.line_height) as usize,
        left: rect.left() - layer_left,
        right: rect.right() - layer_left,
    })
}

/// The first index in `0..len` where `is_before` is false, by binary search.
fn partition_point(len: usize, is_before: impl Fn(usize) -> bool) -> usize {
    let (mut low, mut high) = (0, len);
    while low < high {
        let middle = low + (high - low) / 2;
        if is_before(middle) {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    low
}
