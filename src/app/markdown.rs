use std::sync::Arc;

use egui::{Galley, Pos2, Rangef, Rect, Sense, StrokeKind, Ui, Vec2, pos2, vec2};

use super::selection::{Lead, LinkSpan, Part, Region, RegionText, TextKey, TranscriptSelection};
use super::*;
use crate::markdown::{
    Block, BlockKind, CellAlign, Document, Gap, Marker, Marks, Rich, Role, Style as Inline, Table,
};

const BODY: Color32 = Color32::from_rgb(220, 226, 233);
const STRONG: Color32 = Color32::from_rgb(250, 252, 255);
const HEADING: Color32 = Color32::from_rgb(242, 246, 250);
const QUOTE_TEXT: Color32 = Color32::from_rgb(180, 192, 206);
const QUOTE_BAR: Color32 = Color32::from_rgb(66, 86, 110);
const INLINE_CODE: Color32 = Color32::from_rgb(150, 205, 255);
const INLINE_CODE_FILL: Color32 = Color32::from_rgb(30, 37, 47);
const LINK: Color32 = Color32::from_rgb(112, 180, 255);
const MARKER: Color32 = Color32::from_rgb(138, 154, 172);
const RULE: Color32 = Color32::from_rgb(52, 60, 71);
const TABLE_LINE: Color32 = Color32::from_rgb(50, 58, 69);
const TABLE_HEAD: Color32 = Color32::from_rgb(29, 35, 44);
const TABLE_STRIPE: Color32 = Color32::from_rgb(25, 29, 36);
const CODE_FILL: Color32 = Color32::from_rgb(17, 20, 25);
const CODE_STROKE: Color32 = Color32::from_rgb(51, 59, 69);
const CODE_TEXT: Color32 = Color32::from_rgb(217, 224, 232);
const CODE_LABEL: Color32 = Color32::from_rgb(132, 177, 255);
const MATH_FILL: Color32 = Color32::from_rgb(15, 25, 38);
const MATH_STROKE: Color32 = Color32::from_rgb(44, 70, 98);
const MATH_TEXT: Color32 = Color32::from_rgb(168, 214, 255);

const MEASURE_EMS: f32 = 48.0;
const LINE_SPACING: f32 = 1.5;
const LIST_INDENT_EMS: f32 = 1.6;
const QUOTE_INDENT_EMS: f32 = 1.1;

pub(super) const NO_DRAG_SCROLL: egui::scroll_area::ScrollSource =
    egui::scroll_area::ScrollSource {
        scroll_bar: true,
        drag: false,
        mouse_wheel: true,
    };

#[derive(Debug)]
pub(super) struct Sink<'a> {
    pub(super) selection: &'a mut TranscriptSelection,
    pub(super) turn: i64,
    pub(super) part: Part,
}

impl Sink<'_> {
    fn key(&self, block: usize, cell: usize) -> TextKey {
        TextKey {
            turn: self.turn,
            part: self.part,
            block: u32::try_from(block).unwrap_or(u32::MAX),
            cell: u32::try_from(cell).unwrap_or(u32::MAX),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Look {
    size: f32,
    line: f32,
    color: Color32,
    strong: Color32,
}

impl Look {
    fn body(size: f32, color: Color32) -> Self {
        Self {
            size,
            line: size * LINE_SPACING,
            color,
            strong: STRONG,
        }
    }

    fn format(&self, style: Inline) -> TextFormat {
        let mut format = TextFormat {
            font_id: FontId::proportional(self.size),
            color: if style.marks.contains(Marks::STRONG) {
                self.strong
            } else {
                self.color
            },
            line_height: Some(self.line),
            italics: style.marks.contains(Marks::EMPHASIS),
            ..Default::default()
        };
        if style.marks.contains(Marks::CODE) {
            format.font_id = FontId::monospace((self.size * 0.9).round());
            format.color = INLINE_CODE;
            format.background = INLINE_CODE_FILL;
            format.expand_bg = 1.5;
            format.line_height = None;
            format.valign = Align::TOP;
        }
        if style.link.is_some() {
            format.color = LINK;
            format.underline = Stroke::new(1.0_f32, LINK.gamma_multiply(0.55));
        }
        if style.marks.contains(Marks::STRIKE) {
            format.strikethrough = Stroke::new(1.0_f32, format.color);
        }
        format
    }
}

fn look_for(role: Role, quote: u8, size: f32) -> Look {
    let heading = |scale: f32| Look {
        size: (size * scale).round(),
        line: (size * scale * 1.3).round(),
        color: HEADING,
        strong: HEADING,
    };
    match role {
        Role::Heading(1) => heading(1.55),
        Role::Heading(2) => heading(1.32),
        Role::Heading(3) => heading(1.16),
        Role::Heading(_) | Role::Title => heading(1.06),
        Role::Body if quote > 0 => Look::body(size, QUOTE_TEXT),
        Role::Body => Look::body(size, BODY),
    }
}

fn prose_width(size: f32) -> f32 {
    size * MEASURE_EMS
}

fn gap_height(gap: Gap, size: f32) -> f32 {
    size * match gap {
        Gap::None => 0.0,
        Gap::Tight => 0.3,
        Gap::AfterHeading => 0.45,
        Gap::Paragraph => 0.85,
        Gap::Section => 1.4,
    }
}

fn indent_of(block: &Block, size: f32) -> f32 {
    size * (f32::from(block.quote) * QUOTE_INDENT_EMS + f32::from(block.depth) * LIST_INDENT_EMS)
}

fn lead_of(block: &Block) -> Lead {
    match block.gap {
        Gap::Tight => Lead::Line,
        _ => Lead::Paragraph,
    }
}

fn layout(ui: &Ui, job: LayoutJob) -> Arc<Galley> {
    ui.fonts_mut(|fonts| fonts.layout_job(job))
}

fn rich_job(
    rich: &Rich,
    look: Look,
    wrap: f32,
    search: &mut InChatSearchRender<'_>,
) -> (LayoutJob, bool) {
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap;
    if rich.spans.is_empty() {
        job.append(&rich.text, 0.0, look.format(Inline::default()));
        return (job, false);
    }
    let mut current = false;
    for span in &rich.spans {
        current |= append_search_highlighted(
            &mut job,
            &rich.text[span.range.clone()],
            &look.format(span.style),
            search,
        );
    }
    (job, current)
}

fn link_spans(rich: &Rich) -> Vec<LinkSpan> {
    if rich.links.is_empty() {
        return Vec::new();
    }
    rich.spans
        .iter()
        .filter_map(|span| {
            let url = rich.links.get(span.style.link?)?;
            Some(LinkSpan {
                bytes: span.range.clone(),
                url: url.clone(),
            })
        })
        .collect()
}

#[derive(Debug)]
struct Painted {
    block: usize,
    cell: usize,
    hit: Rect,
    origin: Pos2,
    galley: Arc<Galley>,
    color: Color32,
}

fn place(
    ui: &Ui,
    sink: Option<&mut Sink<'_>>,
    painted: Painted,
    text: impl FnOnce() -> RegionText,
) {
    let Painted {
        block,
        cell,
        hit,
        origin,
        galley,
        color,
    } = painted;
    match sink {
        Some(sink) => {
            let key = sink.key(block, cell);
            sink.selection.show(
                ui,
                Region {
                    key,
                    hit,
                    origin,
                    galley,
                },
                color,
                text,
            );
        }
        None => {
            if ui.is_rect_visible(hit) {
                ui.painter().galley(origin, galley, color);
            }
        }
    }
}

fn reveal_match(ui: &Ui, rect: Rect, current: bool, search: &mut InChatSearchRender<'_>) {
    if current && search.scroll_to_current {
        ui.scroll_to_rect(rect, Some(Align::Center));
        search.scrolled_to_current = true;
    }
}

pub(super) fn render_document(
    ui: &mut Ui,
    document: &Document,
    id: egui::Id,
    search: &mut InChatSearchRender<'_>,
    sink: Option<&mut Sink<'_>>,
) {
    let size = body_size(ui);
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut pen = Pen {
            search,
            sink,
            id,
            size,
            width: ui.available_width(),
        };
        let mut previous_quote = 0;
        for (index, block) in document.blocks.iter().enumerate() {
            let gap = gap_height(block.gap, size);
            if gap > 0.0 {
                ui.add_space(gap);
            }
            let top = ui.cursor().top();
            pen.block(ui, index, block);
            paint_quote_bars(
                ui,
                QuoteBars {
                    depth: block.quote,
                    continued: previous_quote,
                    span: Rangef::new(top, ui.min_rect().bottom()),
                    gap,
                },
                size,
            );
            previous_quote = block.quote;
        }
    });
}

#[derive(Clone, Copy, Debug)]
struct QuoteBars {
    depth: u8,
    continued: u8,
    span: Rangef,
    gap: f32,
}

fn paint_quote_bars(ui: &Ui, bars: QuoteBars, size: f32) {
    let left = ui.max_rect().left();
    for level in 1..=bars.depth {
        let top = if bars.continued >= level {
            bars.span.min - bars.gap
        } else {
            bars.span.min
        };
        let x = left + size * (f32::from(level - 1) * QUOTE_INDENT_EMS + 0.15);
        ui.painter().rect_filled(
            Rect::from_min_max(pos2(x, top), pos2(x + 3.0, bars.span.max)),
            1.5,
            QUOTE_BAR,
        );
    }
}

fn paint_marker(ui: &Ui, marker: Marker, depth: u8, origin: Pos2, look: Look) {
    let size = look.size;
    let row = ui.fonts_mut(|fonts| fonts.row_height(&FontId::proportional(size)));
    let center = pos2(
        origin.x - size * LIST_INDENT_EMS * 0.5,
        origin.y + row * 0.55,
    );
    let painter = ui.painter();
    match marker {
        Marker::Bullet => match depth {
            0 | 1 => {
                painter.circle_filled(center, size * 0.17, MARKER);
            }
            2 => {
                painter.circle_stroke(center, size * 0.16, Stroke::new(1.2_f32, MARKER));
            }
            _ => {
                painter.rect_filled(
                    Rect::from_center_size(center, vec2(size * 0.28, size * 0.28)),
                    1.0,
                    MARKER,
                );
            }
        },
        Marker::Number(number) => {
            let galley =
                painter.layout_no_wrap(format!("{number}."), FontId::proportional(size), MARKER);
            let at = pos2(origin.x - size * 0.4 - galley.size().x, origin.y);
            painter.galley(at, galley, MARKER);
        }
        Marker::Task(checked) => {
            let rect = Rect::from_center_size(center, vec2(size * 0.75, size * 0.75));
            if checked {
                painter.rect_filled(rect, 3.0, ACCENT);
                let tick = [
                    pos2(rect.left() + rect.width() * 0.22, rect.center().y),
                    pos2(
                        rect.left() + rect.width() * 0.43,
                        rect.bottom() - rect.height() * 0.25,
                    ),
                    pos2(
                        rect.right() - rect.width() * 0.2,
                        rect.top() + rect.height() * 0.25,
                    ),
                ];
                painter.line(tick.to_vec(), Stroke::new(1.6_f32, Color32::WHITE));
            } else {
                painter.rect_stroke(rect, 3.0, Stroke::new(1.2_f32, MARKER), StrokeKind::Inside);
            }
        }
    }
}

fn hover_link(ui: &Ui, rich: &Rich, galley: &Galley, origin: Pos2, rect: Rect, index: usize) {
    let Some(pointer) = ui.ctx().pointer_hover_pos() else {
        return;
    };
    let chars = galley.cursor_from_pos(pointer - origin).index;
    let byte = selection::byte_at(&rich.text, chars);
    let Some(url) = rich.link_at(byte) else {
        return;
    };
    if selection::opens_in_browser(url) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    ui.interact(rect, ui.id().with(("link", index)), Sense::hover())
        .on_hover_text_at_pointer(url);
}

#[derive(Clone, Copy, Debug)]
struct Boxed<'a> {
    label: &'a str,
    text: &'a Arc<str>,
    fill: Color32,
    stroke: Color32,
    color: Color32,
    salt: &'static str,
}

#[derive(Clone, Debug)]
struct Grid {
    widths: Vec<f32>,
    pad: Vec2,
    head: Look,
    body: Look,
}

impl Grid {
    fn look(&self, row: usize) -> Look {
        if row == 0 { self.head } else { self.body }
    }

    fn total(&self) -> f32 {
        self.widths.iter().sum()
    }
}

pub(super) fn column_widths(natural: &[f32], minimum: &[f32], available: f32) -> Vec<f32> {
    let total_natural: f32 = natural.iter().sum();
    if total_natural <= available {
        return natural.to_vec();
    }
    let total_minimum: f32 = minimum.iter().sum();
    if total_minimum >= available || total_natural <= total_minimum {
        return minimum.to_vec();
    }
    let share = (available - total_minimum) / (total_natural - total_minimum);
    natural
        .iter()
        .zip(minimum)
        .map(|(natural, minimum)| minimum + (natural - minimum) * share)
        .collect()
}

fn column_bounds(
    ui: &Ui,
    table: &Table,
    [head, body]: [Look; 2],
    pad: Vec2,
) -> (Vec<f32>, Vec<f32>) {
    let columns = table.columns();
    let size = body.size;
    let mut natural = vec![size * 3.0; columns];
    let mut minimum = vec![size * 3.0; columns];
    let mut quiet = InChatSearchRender::new("", None, false);
    for (row_index, row) in table.rows.iter().enumerate() {
        let look = if row_index == 0 { head } else { body };
        for (column, cell) in row.iter().enumerate().take(columns) {
            let (job, _) = rich_job(cell, look, f32::INFINITY, &mut quiet);
            let galley = layout(ui, job);
            natural[column] = natural[column].max(galley.size().x + 2.0 * pad.x + 1.0);
            let longest = cell
                .text
                .split_whitespace()
                .map(|word| word.chars().count())
                .max()
                .unwrap_or(0);
            let chars = f32::from(u16::try_from(longest).unwrap_or(u16::MAX));
            let word = (chars * size * 0.56 + 2.0 * pad.x).min(size * 14.0);
            minimum[column] = minimum[column].max(word);
        }
    }
    for (minimum, natural) in minimum.iter_mut().zip(&natural) {
        *minimum = minimum.min(*natural);
    }
    (natural, minimum)
}

#[derive(Debug)]
struct Pen<'a, 'q, 's> {
    search: &'a mut InChatSearchRender<'q>,
    sink: Option<&'a mut Sink<'s>>,
    id: egui::Id,
    size: f32,
    width: f32,
}

impl Pen<'_, '_, '_> {
    fn place(&mut self, ui: &Ui, painted: Painted, text: impl FnOnce() -> RegionText) {
        place(ui, self.sink.as_deref_mut(), painted, text);
    }

    fn reveal(&mut self, ui: &Ui, rect: Rect, current: bool) {
        reveal_match(ui, rect, current, self.search);
    }

    fn block(&mut self, ui: &mut Ui, index: usize, block: &Block) {
        match &block.kind {
            BlockKind::Text { role, rich } => self.text(ui, index, block, *role, rich),
            BlockKind::Code { language, code } => self.boxed(
                ui,
                index,
                block,
                Boxed {
                    label: language,
                    text: code,
                    fill: CODE_FILL,
                    stroke: CODE_STROKE,
                    color: CODE_TEXT,
                    salt: "code",
                },
            ),
            BlockKind::Math(math) => self.boxed(
                ui,
                index,
                block,
                Boxed {
                    label: "",
                    text: math,
                    fill: MATH_FILL,
                    stroke: MATH_STROKE,
                    color: MATH_TEXT,
                    salt: "math",
                },
            ),
            BlockKind::Table(table) => self.table(ui, index, block, table),
            BlockKind::Rule => self.rule(ui, block),
        }
    }

    fn text(&mut self, ui: &mut Ui, index: usize, block: &Block, role: Role, rich: &Rich) {
        let size = self.size;
        let look = look_for(role, block.quote, size);
        let indent = indent_of(block, size);
        let wrap = (prose_width(size).min(self.width) - indent).max(size * 8.0);
        let (job, current) = rich_job(rich, look, wrap, self.search);
        let galley = layout(ui, job);
        let (rect, _) = ui.allocate_exact_size(vec2(self.width, galley.size().y), Sense::hover());
        let origin = pos2(rect.left() + indent, rect.top());
        if let Some(marker) = block.marker {
            paint_marker(ui, marker, block.depth, origin, look);
        }
        if matches!(role, Role::Heading(1 | 2)) {
            let (line, _) = ui.allocate_exact_size(vec2(self.width, size * 0.45), Sense::hover());
            ui.painter().hline(
                origin.x..=rect.right(),
                line.top() + size * 0.2,
                Stroke::new(1.0_f32, RULE),
            );
        }
        self.reveal(ui, rect, current);
        let hovered_link =
            (!rich.links.is_empty() && ui.rect_contains_pointer(rect)).then(|| Arc::clone(&galley));
        self.place(
            ui,
            Painted {
                block: index,
                cell: 0,
                hit: rect,
                origin,
                galley,
                color: look.color,
            },
            || RegionText {
                text: Arc::clone(&rich.text),
                lead: lead_of(block),
                marker: block.marker,
                depth: block.depth,
                links: link_spans(rich),
            },
        );
        if let Some(galley) = hovered_link {
            hover_link(ui, rich, &galley, origin, rect, index);
        }
    }

    fn boxed(&mut self, ui: &mut Ui, index: usize, block: &Block, boxed: Boxed<'_>) {
        let size = self.size;
        let indent = indent_of(block, size);
        let outer = Rect::from_min_size(
            pos2(ui.cursor().left() + indent, ui.cursor().top()),
            vec2((self.width - indent).max(size * 8.0), f32::INFINITY),
        );
        if let Some(marker) = block.marker {
            paint_marker(
                ui,
                marker,
                block.depth,
                pos2(outer.left(), outer.top() + size * 0.6),
                Look::body(size, BODY),
            );
        }
        let scroll_id = self.id.with((boxed.salt, index));
        ui.scope_builder(egui::UiBuilder::new().max_rect(outer), |ui| {
            Frame::default()
                .fill(boxed.fill)
                .stroke(Stroke::new(1.0_f32, boxed.stroke))
                .corner_radius(egui::CornerRadius::same(8))
                .inner_margin(Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 6.0;
                    ui.horizontal(|ui| {
                        if !boxed.label.is_empty() {
                            ui.label(RichText::new(boxed.label).small().color(CODE_LABEL));
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .small_button("Copy")
                                .on_hover_text("Copy this block.")
                                .clicked()
                            {
                                ui.ctx().copy_text(boxed.text.to_string());
                            }
                        });
                    });
                    ScrollArea::horizontal()
                        .id_salt(scroll_id)
                        .scroll_source(NO_DRAG_SCROLL)
                        .show(ui, |ui| {
                            let format = TextFormat {
                                font_id: FontId::monospace(size),
                                color: boxed.color,
                                ..Default::default()
                            };
                            let mut job = LayoutJob::default();
                            let current = append_search_highlighted(
                                &mut job,
                                boxed.text,
                                &format,
                                self.search,
                            );
                            let galley = layout(ui, job);
                            let (rect, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
                            self.reveal(ui, rect, current);
                            self.place(
                                ui,
                                Painted {
                                    block: index,
                                    cell: 0,
                                    hit: rect,
                                    origin: rect.min,
                                    galley,
                                    color: boxed.color,
                                },
                                || RegionText {
                                    text: Arc::clone(boxed.text),
                                    lead: lead_of(block),
                                    marker: block.marker,
                                    depth: block.depth,
                                    links: Vec::new(),
                                },
                            );
                        });
                });
        });
    }

    fn table(&mut self, ui: &mut Ui, index: usize, block: &Block, table: &Table) {
        if table.columns() == 0 {
            return;
        }
        let size = self.size;
        let indent = indent_of(block, size);
        let available = (self.width - indent).max(size * 10.0);
        let body = Look {
            line: size * 1.4,
            ..Look::body(size, BODY)
        };
        let head = Look {
            color: STRONG,
            ..body
        };
        let pad = vec2((size * 0.6).round(), (size * 0.38).round());
        let (natural, minimum) = column_bounds(ui, table, [head, body], pad);
        let grid = Grid {
            widths: column_widths(&natural, &minimum, available),
            pad,
            head,
            body,
        };
        let outer = Rect::from_min_size(
            pos2(ui.cursor().left() + indent, ui.cursor().top()),
            vec2(available, f32::INFINITY),
        );
        if let Some(marker) = block.marker {
            paint_marker(
                ui,
                marker,
                block.depth,
                pos2(outer.left(), outer.top() + pad.y),
                body,
            );
        }
        let overflows = grid.total() > available + 0.5;
        let scroll_id = self.id.with(("table", index));
        ui.scope_builder(egui::UiBuilder::new().max_rect(outer), |ui| {
            if overflows {
                ScrollArea::horizontal()
                    .id_salt(scroll_id)
                    .scroll_source(NO_DRAG_SCROLL)
                    .show(ui, |ui| self.grid(ui, index, block, table, &grid));
            } else {
                self.grid(ui, index, block, table, &grid);
            }
        });
    }

    fn grid(&mut self, ui: &mut Ui, index: usize, block: &Block, table: &Table, grid: &Grid) {
        let columns = grid.widths.len();
        let empty = Rich::plain("");
        let mut rows = Vec::with_capacity(table.rows.len());
        for (row_index, row) in table.rows.iter().enumerate() {
            let look = grid.look(row_index);
            let mut cells = Vec::with_capacity(columns);
            let mut height: f32 = 0.0;
            for (column, width) in grid.widths.iter().enumerate() {
                let cell = row.get(column).unwrap_or(&empty);
                let (job, current) = rich_job(cell, look, width - 2.0 * grid.pad.x, self.search);
                let galley = layout(ui, job);
                height = height.max(galley.size().y);
                cells.push((galley, current));
            }
            rows.push((height + 2.0 * grid.pad.y, cells));
        }
        let total = grid.total();
        let table_height: f32 = rows.iter().map(|(height, _)| height).sum();
        let (rect, _) = ui.allocate_exact_size(vec2(total, table_height), Sense::hover());
        let mut y = rect.top();
        for (row_index, (height, _)) in rows.iter().enumerate() {
            let row_rect = Rect::from_min_size(pos2(rect.left(), y), vec2(total, *height));
            if row_index == 0 {
                ui.painter().rect_filled(
                    row_rect,
                    egui::CornerRadius {
                        nw: 6,
                        ne: 6,
                        sw: 0,
                        se: 0,
                    },
                    TABLE_HEAD,
                );
            } else if row_index % 2 == 0 {
                ui.painter().rect_filled(row_rect, 0.0, TABLE_STRIPE);
            }
            if row_index > 0 {
                ui.painter()
                    .hline(rect.x_range(), y, Stroke::new(1.0_f32, TABLE_LINE));
            }
            y += height;
        }
        let mut x = rect.left();
        for width in &grid.widths[..columns - 1] {
            x += width;
            ui.painter()
                .vline(x, rect.y_range(), Stroke::new(1.0_f32, TABLE_LINE));
        }
        ui.painter().rect_stroke(
            rect,
            egui::CornerRadius::same(6),
            Stroke::new(1.0_f32, TABLE_LINE),
            StrokeKind::Inside,
        );

        let mut y = rect.top();
        for (row_index, (height, cells)) in rows.into_iter().enumerate() {
            let mut x = rect.left();
            for (column, (galley, current)) in cells.into_iter().enumerate() {
                let width = grid.widths[column];
                let cell_rect = Rect::from_min_size(pos2(x, y), vec2(width, height));
                let room = width - 2.0 * grid.pad.x - galley.size().x;
                let shift = match table.alignments.get(column) {
                    Some(CellAlign::Center) => room / 2.0,
                    Some(CellAlign::Right) => room,
                    _ => 0.0,
                }
                .max(0.0);
                let origin = pos2(x + grid.pad.x + shift, y + grid.pad.y);
                self.reveal(ui, cell_rect, current);
                let lead = if column > 0 {
                    Lead::Cell
                } else if row_index > 0 {
                    Lead::Line
                } else {
                    lead_of(block)
                };
                let source = table.rows[row_index].get(column);
                self.place(
                    ui,
                    Painted {
                        block: index,
                        cell: row_index * columns + column,
                        hit: cell_rect,
                        origin,
                        galley,
                        color: grid.look(row_index).color,
                    },
                    || RegionText {
                        text: source.map_or_else(|| Arc::from(""), |cell| Arc::clone(&cell.text)),
                        lead,
                        marker: block.marker.filter(|_| row_index == 0 && column == 0),
                        depth: block.depth,
                        links: source.map(link_spans).unwrap_or_default(),
                    },
                );
                x += width;
            }
            y += height;
        }
    }

    fn rule(&self, ui: &mut Ui, block: &Block) {
        let (rect, _) = ui.allocate_exact_size(vec2(self.width, self.size), Sense::hover());
        let x = rect.left() + indent_of(block, self.size);
        ui.painter().hline(
            x..=rect.right(),
            rect.center().y,
            Stroke::new(1.0_f32, RULE),
        );
    }
}

pub(super) fn render_plain(
    ui: &mut Ui,
    text: &str,
    color: Color32,
    search: &mut InChatSearchRender<'_>,
    sink: Option<&mut Sink<'_>>,
) {
    let size = body_size(ui);
    let look = Look::body(size, color);
    let width = ui.available_width();
    let mut job = LayoutJob::default();
    job.wrap.max_width = width;
    let current =
        append_search_highlighted(&mut job, text, &look.format(Inline::default()), search);
    let galley = layout(ui, job);
    let (rect, _) = ui.allocate_exact_size(vec2(width, galley.size().y), Sense::hover());
    reveal_match(ui, rect, current, search);
    place(
        ui,
        sink,
        Painted {
            block: 0,
            cell: 0,
            hit: rect,
            origin: rect.min,
            galley,
            color,
        },
        || RegionText {
            text: Arc::from(text),
            lead: Lead::Paragraph,
            marker: None,
            depth: 0,
            links: Vec::new(),
        },
    );
}

pub(super) fn append_search_highlighted(
    job: &mut LayoutJob,
    text: &str,
    format: &TextFormat,
    search: &mut InChatSearchRender<'_>,
) -> bool {
    let ranges = search_match_ranges(text, search.query);
    if ranges.is_empty() {
        job.append(text, 0.0, format.clone());
        return false;
    }

    let mut cursor = 0;
    let mut contains_current_match = false;
    for (start, end) in ranges {
        if start > cursor {
            job.append(&text[cursor..start], 0.0, format.clone());
        }
        let is_current =
            search.current_match_index == Some(search.seen_matches) && search.is_active();
        if is_current {
            contains_current_match = true;
        }
        job.append(
            &text[start..end],
            0.0,
            search_highlight_format(format, is_current),
        );
        search.seen_matches += 1;
        cursor = end;
    }

    if cursor < text.len() {
        job.append(&text[cursor..], 0.0, format.clone());
    }
    contains_current_match
}

pub(super) fn search_highlight_format(format: &TextFormat, is_current: bool) -> TextFormat {
    let mut highlighted = format.clone();
    if is_current {
        highlighted.background = Color32::from_rgb(35, 105, 176);
        highlighted.color = Color32::WHITE;
        highlighted.expand_bg = 3.0;
    } else {
        highlighted.background = Color32::from_rgb(142, 93, 20);
        highlighted.color = Color32::from_rgb(255, 247, 205);
        highlighted.expand_bg = 2.0;
    }
    highlighted
}

pub(super) fn search_match_ranges(text: &str, query: &str) -> Vec<(usize, usize)> {
    bigtext::find_all(text, query)
}
