use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

use eframe::egui::{
    self, Color32, Context, CursorIcon, Galley, PointerButton, Pos2, Rangef, Rect, Ui,
    text::CCursor,
    text_selection::{CCursorRange, visuals::paint_text_selection},
};

use crate::markdown::Marker;

const EDGE: f32 = 6.0;
const SCROLL_PER_POINT: f32 = 14.0;
const MAX_SCROLL_SPEED: f32 = 3_000.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum Part {
    Prompt,
    PromptFull,
    Error,
    Answer,
    Thinking,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) struct TextKey {
    pub(super) turn: i64,
    pub(super) part: Part,
    pub(super) block: u32,
    pub(super) cell: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct TextPoint {
    pub(super) key: TextKey,
    pub(super) offset: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Lead {
    Paragraph,
    Line,
    Cell,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct LinkSpan {
    pub(super) bytes: Range<usize>,
    pub(super) url: String,
}

#[derive(Clone, Debug)]
pub(super) struct RegionText {
    pub(super) text: Arc<str>,
    pub(super) lead: Lead,
    pub(super) marker: Option<Marker>,
    pub(super) depth: u8,
    pub(super) links: Vec<LinkSpan>,
}

#[derive(Clone, Debug)]
pub(super) struct Region {
    pub(super) key: TextKey,
    pub(super) hit: Rect,
    pub(super) origin: Pos2,
    pub(super) galley: Arc<Galley>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Extent {
    anchor: TextPoint,
    focus: TextPoint,
}

impl Extent {
    fn at(point: TextPoint) -> Self {
        Self {
            anchor: point,
            focus: point,
        }
    }

    fn ordered(self) -> (TextPoint, TextPoint) {
        if self.anchor <= self.focus {
            (self.anchor, self.focus)
        } else {
            (self.focus, self.anchor)
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Drag {
    moved: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Clicks {
    Single,
    Double,
    Triple,
}

#[derive(Debug, Default)]
pub(super) struct TranscriptSelection {
    conversation: Option<i64>,
    extent: Option<Extent>,
    drag: Option<Drag>,
    regions: Vec<Region>,
    texts: BTreeMap<TextKey, RegionText>,
}

impl TranscriptSelection {
    pub(super) fn begin_frame(&mut self, conversation: Option<i64>) {
        if self.conversation != conversation {
            self.clear();
            self.conversation = conversation;
        }
        self.regions.clear();
    }

    pub(super) fn clear(&mut self) {
        self.extent = None;
        self.drag = None;
        self.texts.clear();
    }

    pub(super) fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub(super) fn select(&mut self, anchor: TextPoint, focus: TextPoint) {
        self.extent = Some(Extent { anchor, focus });
    }

    pub(super) fn show(
        &mut self,
        ui: &Ui,
        mut region: Region,
        color: Color32,
        text: impl FnOnce() -> RegionText,
    ) {
        let clip = ui.clip_rect();
        region.hit = Rect::from_x_y_ranges(
            Rangef::new(
                region.hit.left().max(clip.left()),
                region.hit.right().min(clip.right()),
            ),
            region.hit.y_range(),
        );
        let mut galley = Arc::clone(&region.galley);
        if let Some((start, end)) = self.extent.map(Extent::ordered) {
            let length = galley.end().index;
            if let Some(range) = selected_chars(start, end, region.key, length) {
                paint_text_selection(
                    &mut galley,
                    ui.visuals(),
                    &CCursorRange::two(CCursor::new(range.start), CCursor::new(range.end)),
                    None,
                );
            }
        }
        if ui.is_rect_visible(region.hit) {
            ui.painter().galley(region.origin, galley, color);
            if ui.rect_contains_pointer(region.hit) {
                ui.ctx().set_cursor_icon(CursorIcon::Text);
            }
        }
        if self.extent.is_some() || ui.rect_contains_pointer(region.hit) {
            self.texts.insert(region.key, text());
        }
        self.regions.push(region);
    }

    pub(super) fn interact(&mut self, ui: &Ui, viewport: Rect, column: Rangef) {
        let ctx = ui.ctx();
        let (pressed, released, down, pointer, shift, clicks, dt) = ui.input(|input| {
            let clicks = if input.pointer.button_triple_clicked(PointerButton::Primary) {
                Clicks::Triple
            } else if input.pointer.button_double_clicked(PointerButton::Primary) {
                Clicks::Double
            } else {
                Clicks::Single
            };
            (
                input.pointer.primary_pressed(),
                input.pointer.primary_released(),
                input.pointer.primary_down(),
                input.pointer.interact_pos(),
                input.modifiers.shift,
                clicks,
                input.stable_dt.min(0.05),
            )
        });

        if pressed && let Some(pos) = pointer {
            let on_transcript = ui.rect_contains_pointer(viewport);
            match on_transcript.then(|| hit(&self.regions, pos)).flatten() {
                Some(point) => {
                    self.extent = Some(match self.extent {
                        Some(extent) if shift => Extent {
                            focus: point,
                            ..extent
                        },
                        _ => Extent::at(point),
                    });
                    self.drag = Some(Drag::default());
                    ctx.memory_mut(|memory| {
                        if let Some(id) = memory.focused() {
                            memory.surrender_focus(id);
                        }
                    });
                }
                None if on_transcript && !column.contains(pos.x) => {}
                None => self.clear(),
            }
        }

        let Some(mut drag) = self.drag else {
            return;
        };
        ctx.set_cursor_icon(CursorIcon::Text);
        if let Some(pos) = pointer {
            if let Some(point) = nearest(&self.regions, pos)
                && let Some(extent) = &mut self.extent
                && extent.focus != point
            {
                extent.focus = point;
                drag.moved = true;
            }
            let speed = edge_speed(pos.y, viewport.y_range());
            if down && speed != 0.0 {
                ui.scroll_with_delta_animation(
                    egui::vec2(0.0, speed * dt),
                    egui::style::ScrollAnimation::none(),
                );
                ctx.request_repaint();
            }
        }
        if released || !down {
            self.drag = None;
            self.finish_click(ctx, clicks, drag);
        } else {
            self.drag = Some(drag);
        }
    }

    fn finish_click(&mut self, ctx: &Context, clicks: Clicks, drag: Drag) {
        let Some(extent) = self.extent else {
            return;
        };
        let focus = extent.focus;
        let Some(region) = self.texts.get(&focus.key) else {
            return;
        };
        let point = |offset: usize| TextPoint {
            key: focus.key,
            offset,
        };
        match clicks {
            Clicks::Double => {
                let word = word_at(&region.text, focus.offset);
                self.select(point(word.start), point(word.end));
            }
            Clicks::Triple => {
                let length = region.text.chars().count();
                self.select(point(0), point(length));
            }
            Clicks::Single if !drag.moved && extent.anchor == focus => {
                let byte = byte_at(&region.text, focus.offset);
                if let Some(link) = region.links.iter().find(|link| link.bytes.contains(&byte))
                    && opens_in_browser(&link.url)
                {
                    ctx.open_url(egui::OpenUrl::new_tab(&link.url));
                }
            }
            Clicks::Single => {}
        }
    }

    pub(super) fn copied_text(&self) -> Option<String> {
        let (start, end) = self.extent?.ordered();
        let text = copy_text(&self.texts, start, end);
        (!text.is_empty()).then_some(text)
    }
}

fn selected_chars(
    start: TextPoint,
    end: TextPoint,
    key: TextKey,
    length: usize,
) -> Option<Range<usize>> {
    if key < start.key || key > end.key {
        return None;
    }
    let from = if key == start.key {
        start.offset.min(length)
    } else {
        0
    };
    let to = if key == end.key {
        end.offset.min(length)
    } else {
        length
    };
    (from < to).then_some(from..to)
}

fn copy_text(texts: &BTreeMap<TextKey, RegionText>, start: TextPoint, end: TextPoint) -> String {
    let mut out = String::new();
    let mut previous: Option<TextKey> = None;
    for (key, region) in texts.range(start.key..=end.key) {
        let length = region.text.chars().count();
        let Some(range) = selected_chars(start, end, *key, length) else {
            continue;
        };
        if let Some(previous) = previous {
            out.push_str(separator(previous, *key, region.lead));
        }
        if range.start == 0
            && let Some(marker) = region.marker
        {
            out.push_str(&"  ".repeat(usize::from(region.depth.saturating_sub(1))));
            out.push_str(&marker.copy_prefix());
        }
        let from = byte_at(&region.text, range.start);
        let to = byte_at(&region.text, range.end);
        out.push_str(&region.text[from..to]);
        previous = Some(*key);
    }
    out
}

fn separator(previous: TextKey, next: TextKey, lead: Lead) -> &'static str {
    if previous.turn != next.turn || previous.part != next.part {
        return "\n\n";
    }
    if previous.block == next.block {
        return match lead {
            Lead::Cell => "\t",
            Lead::Line | Lead::Paragraph => "\n",
        };
    }
    match lead {
        Lead::Paragraph => "\n\n",
        Lead::Line | Lead::Cell => "\n",
    }
}

pub(super) fn opens_in_browser(url: &str) -> bool {
    url.split_once(':').is_some_and(|(scheme, _)| {
        ["http", "https", "mailto"]
            .iter()
            .any(|allowed| scheme.eq_ignore_ascii_case(allowed))
    })
}

pub(super) fn byte_at(text: &str, chars: usize) -> usize {
    text.char_indices()
        .nth(chars)
        .map_or(text.len(), |(index, _)| index)
}

fn word_at(text: &str, offset: usize) -> Range<usize> {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return 0..0;
    }
    let at = offset.min(chars.len() - 1);
    let class = |ch: char| {
        if ch.is_alphanumeric() || ch == '_' {
            0
        } else if ch.is_whitespace() {
            1
        } else {
            2
        }
    };
    let wanted = class(chars[at]);
    let mut start = at;
    while start > 0 && class(chars[start - 1]) == wanted {
        start -= 1;
    }
    let mut end = at + 1;
    while end < chars.len() && class(chars[end]) == wanted {
        end += 1;
    }
    start..end
}

fn point_in(region: &Region, pos: Pos2) -> TextPoint {
    let local = pos - region.origin;
    TextPoint {
        key: region.key,
        offset: region.galley.cursor_from_pos(local).index,
    }
}

fn hit(regions: &[Region], pos: Pos2) -> Option<TextPoint> {
    regions
        .iter()
        .find(|region| region.hit.contains(pos))
        .map(|region| point_in(region, pos))
}

fn nearest(regions: &[Region], pos: Pos2) -> Option<TextPoint> {
    let in_band = regions
        .iter()
        .filter(|region| region.hit.y_range().contains(pos.y))
        .min_by(|a, b| {
            x_distance(a.hit, pos.x)
                .total_cmp(&x_distance(b.hit, pos.x))
                .then(a.key.cmp(&b.key))
        });
    if let Some(region) = in_band {
        let x = pos.x.clamp(region.hit.left(), region.hit.right());
        return Some(point_in(region, egui::pos2(x, pos.y)));
    }
    let above = regions
        .iter()
        .filter(|region| region.hit.bottom() <= pos.y)
        .max_by(|a, b| {
            a.hit
                .bottom()
                .total_cmp(&b.hit.bottom())
                .then(a.key.cmp(&b.key))
        });
    if let Some(region) = above {
        return Some(TextPoint {
            key: region.key,
            offset: region.galley.end().index,
        });
    }
    regions
        .iter()
        .min_by(|a, b| a.hit.top().total_cmp(&b.hit.top()).then(a.key.cmp(&b.key)))
        .map(|region| TextPoint {
            key: region.key,
            offset: 0,
        })
}

fn x_distance(rect: Rect, x: f32) -> f32 {
    if x < rect.left() {
        rect.left() - x
    } else if x > rect.right() {
        x - rect.right()
    } else {
        0.0
    }
}

fn edge_speed(y: f32, viewport: Rangef) -> f32 {
    let top = viewport.min + EDGE;
    let bottom = viewport.max - EDGE;
    let speed = if y < top {
        (top - y) * SCROLL_PER_POINT
    } else if y > bottom {
        (bottom - y) * SCROLL_PER_POINT
    } else {
        0.0
    };
    speed.clamp(-MAX_SCROLL_SPEED, MAX_SCROLL_SPEED)
}

#[cfg(test)]
mod tests;
