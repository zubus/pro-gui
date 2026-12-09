use std::ops::Range;
use std::sync::Arc;

use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Document {
    pub blocks: Vec<Block>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub kind: BlockKind,
    pub depth: u8,
    pub quote: u8,
    pub marker: Option<Marker>,
    pub gap: Gap,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Math {
    Render,
    Literal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gap {
    None,
    Tight,
    AfterHeading,
    Paragraph,
    Section,
}

#[derive(Clone, Debug, PartialEq)]
pub enum BlockKind {
    Text { role: Role, rich: Rich },
    Code { language: String, code: Arc<str> },
    Math(Arc<str>),
    Table(Table),
    Rule,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Body,
    Heading(u8),
    Title,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Marker {
    Bullet,
    Number(u64),
    Task(bool),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rich {
    pub text: Arc<str>,
    pub spans: Vec<Span>,
    pub links: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub range: Range<usize>,
    pub style: Style,
}

bitflags::bitflags! {
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub struct Marks: u8 {
        const STRONG = 1;
        const EMPHASIS = 1 << 1;
        const CODE = 1 << 2;
        const STRIKE = 1 << 3;
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub marks: Marks,
    pub link: Option<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub alignments: Vec<CellAlign>,
    pub rows: Vec<Vec<Rich>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellAlign {
    Left,
    Center,
    Right,
}

impl Rich {
    pub fn plain(text: &str) -> Self {
        let spans = if text.is_empty() {
            Vec::new()
        } else {
            vec![Span {
                range: 0..text.len(),
                style: Style::default(),
            }]
        };
        Self {
            text: Arc::from(text),
            spans,
            links: Vec::new(),
        }
    }

    pub fn link_at(&self, byte: usize) -> Option<&str> {
        self.spans
            .iter()
            .find(|span| span.range.contains(&byte))
            .and_then(|span| span.style.link)
            .and_then(|index| self.links.get(index))
            .map(String::as_str)
    }
}

impl Table {
    pub fn columns(&self) -> usize {
        self.alignments
            .len()
            .max(self.rows.iter().map(Vec::len).max().unwrap_or(0))
    }
}

impl Marker {
    pub fn copy_prefix(&self) -> String {
        match self {
            Self::Bullet => "- ".to_owned(),
            Self::Number(number) => format!("{number}. "),
            Self::Task(true) => "- [x] ".to_owned(),
            Self::Task(false) => "- [ ] ".to_owned(),
        }
    }
}

pub fn parse(source: &str, math: Math) -> Document {
    let mut builder = Builder::default();
    for segment in segments(source, math) {
        match segment {
            Segment::Markdown(text) => {
                let mut options = Options::ENABLE_TABLES
                    | Options::ENABLE_STRIKETHROUGH
                    | Options::ENABLE_TASKLISTS;
                if math == Math::Render {
                    options |= Options::ENABLE_MATH;
                }
                for event in Parser::new_ext(text, options) {
                    builder.event(event);
                }
                builder.close_text();
                builder.quote = 0;
                builder.lists.clear();
                builder.item_marker = None;
            }
            Segment::Math(text) => builder.push(BlockKind::Math(Arc::from(text)), false),
        }
    }
    Document {
        blocks: builder.blocks,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Segment<'a> {
    Markdown(&'a str),
    Math(&'a str),
}

fn segments(source: &str, math: Math) -> Vec<Segment<'_>> {
    if math == Math::Literal || !source.contains("\\[") {
        return vec![Segment::Markdown(source)];
    }
    let mut segments = Vec::new();
    let mut fence: Option<(char, usize)> = None;
    let mut markdown_start = 0;
    let mut math_start: Option<usize> = None;
    let mut offset = 0;
    for line in source.split_inclusive('\n') {
        let line_start = offset;
        offset += line.len();
        let trimmed = line.trim();
        if let Some(start) = math_start {
            if trimmed == "\\]" {
                segments.push(Segment::Math(
                    source[start..line_start].trim_end_matches(['\n', '\r']),
                ));
                math_start = None;
                markdown_start = offset;
            }
            continue;
        }
        let fence_char = trimmed.chars().next().filter(|ch| *ch == '`' || *ch == '~');
        if let Some(ch) = fence_char {
            let run = trimmed.chars().take_while(|next| *next == ch).count();
            if run >= 3 {
                match fence {
                    None => fence = Some((ch, run)),
                    Some((open, length))
                        if open == ch && run >= length && trimmed[run..].trim().is_empty() =>
                    {
                        fence = None;
                    }
                    Some(_) => {}
                }
                continue;
            }
        }
        if fence.is_none() && trimmed == "\\[" {
            if markdown_start < line_start {
                segments.push(Segment::Markdown(&source[markdown_start..line_start]));
            }
            math_start = Some(offset);
        }
    }
    match math_start {
        Some(start) => segments.push(Segment::Math(
            source[start..].trim_end_matches(['\n', '\r']),
        )),
        None if markdown_start < source.len() => {
            segments.push(Segment::Markdown(&source[markdown_start..]));
        }
        None => {}
    }
    segments
}

#[derive(Debug, Default)]
struct Builder {
    blocks: Vec<Block>,
    text: Option<TextState>,
    strong: u8,
    emphasis: u8,
    strike: u8,
    links: Vec<usize>,
    quote: u8,
    lists: Vec<Option<u64>>,
    item_marker: Option<Marker>,
    table: Option<TableState>,
    code: Option<(String, String)>,
    html: Option<String>,
}

#[derive(Debug)]
struct TextState {
    role: Role,
    implicit: bool,
    text: String,
    spans: Vec<Span>,
    links: Vec<String>,
    display_math_only: bool,
}

#[derive(Debug)]
struct TableState {
    alignments: Vec<CellAlign>,
    rows: Vec<Vec<Rich>>,
    row: Vec<Rich>,
}

impl TextState {
    fn new(role: Role, implicit: bool) -> Self {
        Self {
            role,
            implicit,
            text: String::new(),
            spans: Vec::new(),
            links: Vec::new(),
            display_math_only: true,
        }
    }

    fn append(&mut self, text: &str, style: Style) {
        if text.is_empty() {
            return;
        }
        let start = self.text.len();
        self.text.push_str(text);
        let end = self.text.len();
        match self.spans.last_mut() {
            Some(last) if last.style == style && last.range.end == start => last.range.end = end,
            _ => self.spans.push(Span {
                range: start..end,
                style,
            }),
        }
    }

    fn into_rich(mut self) -> Rich {
        let trimmed = self.text.trim_end().len();
        self.text.truncate(trimmed);
        self.spans.retain_mut(|span| {
            span.range.end = span.range.end.min(trimmed);
            span.range.start < span.range.end
        });
        Rich {
            text: Arc::from(self.text),
            spans: self.spans,
            links: self.links,
        }
    }
}

impl Builder {
    fn style(&self) -> Style {
        let mut marks = Marks::empty();
        marks.set(Marks::STRONG, self.strong > 0);
        marks.set(Marks::EMPHASIS, self.emphasis > 0);
        marks.set(Marks::STRIKE, self.strike > 0);
        Style {
            marks,
            link: self.links.last().copied(),
        }
    }

    fn text_mut(&mut self) -> &mut TextState {
        self.text
            .get_or_insert_with(|| TextState::new(Role::Body, true))
    }

    fn inline(&mut self, text: &str, extra: Marks) {
        let mut style = self.style();
        style.marks |= extra;
        let state = self.text_mut();
        if !text.trim().is_empty() {
            state.display_math_only = false;
        }
        state.append(text, style);
    }

    fn event(&mut self, event: Event<'_>) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) => {
                if let Some((_, code)) = &mut self.code {
                    code.push_str(&text);
                } else if let Some(html) = &mut self.html {
                    html.push_str(&text);
                } else {
                    self.inline(&text, Marks::empty());
                }
            }
            Event::Code(text) | Event::InlineMath(text) => self.inline(&text, Marks::CODE),
            Event::DisplayMath(text) => {
                let mut style = self.style();
                style.marks |= Marks::CODE;
                let state = self.text_mut();
                state.append(text.trim(), style);
            }
            Event::Html(html) => match &mut self.html {
                Some(block) => block.push_str(&html),
                None => self.inline(&html, Marks::empty()),
            },
            Event::InlineHtml(html) => {
                let tag = html.trim().to_ascii_lowercase();
                if matches!(tag.as_str(), "<br>" | "<br/>" | "<br />") {
                    self.inline("\n", Marks::empty());
                } else {
                    self.inline(&html, Marks::empty());
                }
            }
            Event::FootnoteReference(label) => self.inline(&format!("[^{label}]"), Marks::empty()),
            Event::SoftBreak | Event::HardBreak => {
                let style = self.style();
                self.text_mut().append("\n", style);
            }
            Event::Rule => {
                self.close_text();
                self.push(BlockKind::Rule, false);
            }
            Event::TaskListMarker(checked) => self.item_marker = Some(Marker::Task(checked)),
        }
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Paragraph => {
                self.close_text();
                self.text = Some(TextState::new(Role::Body, false));
            }
            Tag::Heading { level, .. } => {
                self.close_text();
                self.text = Some(TextState::new(Role::Heading(heading_level(level)), false));
            }
            Tag::BlockQuote(_) => {
                self.close_text();
                self.quote = self.quote.saturating_add(1);
            }
            Tag::CodeBlock(kind) => {
                self.close_text();
                let language = match kind {
                    CodeBlockKind::Fenced(info) => {
                        info.split_whitespace().next().unwrap_or("").to_owned()
                    }
                    CodeBlockKind::Indented => String::new(),
                };
                self.code = Some((language, String::new()));
            }
            Tag::HtmlBlock => {
                self.close_text();
                self.html = Some(String::new());
            }
            Tag::List(start) => {
                self.close_text();
                self.lists.push(start);
            }
            Tag::Item => {
                self.close_text();
                let marker = match self.lists.last_mut() {
                    Some(Some(next)) => {
                        let number = *next;
                        *next = next.saturating_add(1);
                        Marker::Number(number)
                    }
                    _ => Marker::Bullet,
                };
                self.item_marker = Some(marker);
            }
            Tag::Table(alignments) => {
                self.close_text();
                self.table = Some(TableState {
                    alignments: alignments.into_iter().map(cell_align).collect(),
                    rows: Vec::new(),
                    row: Vec::new(),
                });
            }
            Tag::TableHead | Tag::TableRow => {
                if let Some(table) = &mut self.table {
                    table.row.clear();
                }
            }
            Tag::TableCell => self.text = Some(TextState::new(Role::Body, false)),
            Tag::Emphasis => self.emphasis = self.emphasis.saturating_add(1),
            Tag::Strong => self.strong = self.strong.saturating_add(1),
            Tag::Strikethrough => self.strike = self.strike.saturating_add(1),
            Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. } => {
                let state = self.text_mut();
                state.links.push(dest_url.into_string());
                let index = state.links.len() - 1;
                self.links.push(index);
            }
            Tag::FootnoteDefinition(_)
            | Tag::DefinitionList
            | Tag::DefinitionListTitle
            | Tag::DefinitionListDefinition
            | Tag::MetadataBlock(_) => self.close_text(),
            Tag::Superscript | Tag::Subscript => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::BlockQuote(_) => {
                self.close_text();
                self.quote = self.quote.saturating_sub(1);
            }
            TagEnd::CodeBlock => {
                if let Some((language, mut code)) = self.code.take() {
                    if code.ends_with('\n') {
                        code.pop();
                    }
                    self.push(
                        BlockKind::Code {
                            language,
                            code: Arc::from(code),
                        },
                        false,
                    );
                }
            }
            TagEnd::HtmlBlock => {
                if let Some(html) = self.html.take() {
                    let html = html.trim_end();
                    if !html.is_empty() {
                        let rich = Rich::plain(html);
                        self.push(
                            BlockKind::Text {
                                role: Role::Body,
                                rich,
                            },
                            false,
                        );
                    }
                }
            }
            TagEnd::List(_) => {
                self.close_text();
                self.lists.pop();
            }
            TagEnd::Item => {
                self.close_text();
                if self.item_marker.is_some() {
                    self.push(
                        BlockKind::Text {
                            role: Role::Body,
                            rich: Rich::plain(""),
                        },
                        true,
                    );
                }
            }
            TagEnd::Table => {
                if let Some(table) = self.table.take() {
                    self.push(
                        BlockKind::Table(Table {
                            alignments: table.alignments,
                            rows: table.rows,
                        }),
                        false,
                    );
                }
            }
            TagEnd::TableHead | TagEnd::TableRow => {
                if let Some(table) = &mut self.table {
                    let row = std::mem::take(&mut table.row);
                    table.rows.push(row);
                }
            }
            TagEnd::TableCell => {
                let rich = self
                    .text
                    .take()
                    .map_or_else(|| Rich::plain(""), TextState::into_rich);
                if let Some(table) = &mut self.table {
                    table.row.push(rich);
                }
            }
            TagEnd::Emphasis => self.emphasis = self.emphasis.saturating_sub(1),
            TagEnd::Strong => self.strong = self.strong.saturating_sub(1),
            TagEnd::Strikethrough => self.strike = self.strike.saturating_sub(1),
            TagEnd::Link | TagEnd::Image => {
                self.links.pop();
            }
            TagEnd::Paragraph
            | TagEnd::Heading(_)
            | TagEnd::FootnoteDefinition
            | TagEnd::DefinitionList
            | TagEnd::DefinitionListTitle
            | TagEnd::DefinitionListDefinition
            | TagEnd::MetadataBlock(_) => self.close_text(),
            TagEnd::Superscript | TagEnd::Subscript => {}
        }
    }

    fn close_text(&mut self) {
        let Some(state) = self.text.take() else {
            return;
        };
        let implicit = state.implicit;
        let role = state.role;
        let display_math = state.display_math_only && !state.text.trim().is_empty();
        let rich = state.into_rich();
        if rich.text.is_empty() {
            return;
        }
        if display_math && role == Role::Body {
            self.push(BlockKind::Math(rich.text), implicit);
            return;
        }
        let role = if role == Role::Body
            && !implicit
            && self.lists.is_empty()
            && self.quote == 0
            && is_title(&rich)
        {
            Role::Title
        } else {
            role
        };
        self.push(BlockKind::Text { role, rich }, implicit);
    }

    fn push(&mut self, kind: BlockKind, implicit: bool) {
        let depth = u8::try_from(self.lists.len()).unwrap_or(u8::MAX);
        let heading = |kind: &BlockKind| {
            matches!(
                kind,
                BlockKind::Text {
                    role: Role::Heading(_) | Role::Title,
                    ..
                }
            )
        };
        let gap = match self.blocks.last() {
            None => Gap::None,
            Some(_) if heading(&kind) => Gap::Section,
            Some(previous) if heading(&previous.kind) => Gap::AfterHeading,
            Some(previous) if implicit && depth > 0 && previous.depth > 0 => Gap::Tight,
            Some(_) => Gap::Paragraph,
        };
        self.blocks.push(Block {
            kind,
            depth,
            quote: self.quote,
            marker: self.item_marker.take(),
            gap,
        });
    }
}

fn is_title(rich: &Rich) -> bool {
    !rich.text.contains('\n')
        && rich.text.chars().count() <= 120
        && !rich.spans.is_empty()
        && rich.spans.iter().all(|span| {
            span.style.marks.contains(Marks::STRONG)
                && !span.style.marks.contains(Marks::CODE)
                && span.style.link.is_none()
        })
}

fn heading_level(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

fn cell_align(alignment: Alignment) -> CellAlign {
    match alignment {
        Alignment::Center => CellAlign::Center,
        Alignment::Right => CellAlign::Right,
        Alignment::None | Alignment::Left => CellAlign::Left,
    }
}

#[cfg(test)]
mod tests;
