use eframe::egui::{
    CentralPanel, Context, Event, Id, Modifiers, MouseWheelUnit, RawInput, ScrollArea, pos2, vec2,
};

use super::super::InChatSearchRender;
use super::super::markdown::{NO_DRAG_SCROLL, Sink, render_document};
use super::*;
use crate::markdown::{Document, Math, parse};

const TURN: i64 = 7;

struct Harness {
    ctx: Context,
    selection: TranscriptSelection,
    document: Document,
    screen: Rect,
    offset: f32,
    opened: Vec<String>,
}

impl Harness {
    fn new(document: Document, height: f32) -> Self {
        let ctx = Context::default();
        let _ = ctx.run(RawInput::default(), |_| {});
        let mut harness = Self {
            ctx,
            selection: TranscriptSelection::default(),
            document,
            screen: Rect::from_min_size(Pos2::ZERO, vec2(700.0, height)),
            offset: 0.0,
            opened: Vec::new(),
        };
        harness.frame(Vec::new());
        harness
    }

    fn frame(&mut self, events: Vec<Event>) {
        let raw = RawInput {
            screen_rect: Some(self.screen),
            events,
            ..Default::default()
        };
        let Self {
            ctx,
            selection,
            document,
            offset,
            ..
        } = self;
        let output = ctx.run(raw, |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                selection.begin_frame(Some(1));
                let output = ScrollArea::vertical()
                    .id_salt("transcript")
                    .auto_shrink([false, false])
                    .scroll_source(NO_DRAG_SCROLL)
                    .show(ui, |ui| {
                        ui.style_mut().interaction.selectable_labels = false;
                        let viewport = ui.clip_rect();
                        let column = ui.max_rect().x_range();
                        let mut search = InChatSearchRender::new("", None, false);
                        render_document(
                            ui,
                            document,
                            Id::new("answer"),
                            &mut search,
                            Some(&mut Sink {
                                selection,
                                turn: TURN,
                                part: Part::Answer,
                            }),
                        );
                        selection.interact(ui, viewport, column);
                    });
                *offset = output.state.offset.y;
            });
        });
        self.opened.extend(
            output
                .platform_output
                .commands
                .into_iter()
                .filter_map(|command| match command {
                    egui::OutputCommand::OpenUrl(open) => Some(open.url),
                    _ => None,
                }),
        );
    }

    fn anchor(&self) -> Option<TextPoint> {
        self.selection.extent.map(|extent| extent.anchor)
    }

    fn focus(&self) -> Option<TextPoint> {
        self.selection.extent.map(|extent| extent.focus)
    }

    fn start_of(&self, block: u32) -> Pos2 {
        let region = self
            .selection
            .regions
            .iter()
            .find(|region| region.key.block == block)
            .expect("the block was laid out this frame");
        region.origin + vec2(1.0, 4.0)
    }

    fn char_at(&self, block: u32, index: usize) -> Pos2 {
        let region = self
            .selection
            .regions
            .iter()
            .find(|region| region.key.block == block)
            .expect("the block was laid out this frame");
        let cursor = region.galley.pos_from_cursor(CCursor::new(index));
        region.origin + cursor.center().to_vec2() + vec2(2.0, 0.0)
    }

    fn click(&mut self, pos: Pos2) {
        self.press(pos);
        self.release(pos);
    }

    fn press(&mut self, pos: Pos2) {
        self.frame(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::default(),
            },
        ]);
    }

    fn release(&mut self, pos: Pos2) {
        self.frame(vec![Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::default(),
        }]);
    }

    fn wheel(&mut self, pos: Pos2, frames: usize) {
        for _ in 0..frames {
            self.frame(vec![
                Event::PointerMoved(pos),
                Event::MouseWheel {
                    unit: MouseWheelUnit::Point,
                    delta: vec2(0.0, -120.0),
                    modifiers: Modifiers::default(),
                },
            ]);
        }
    }
}

fn paragraphs(count: usize) -> Document {
    let text = (0..count)
        .map(|index| format!("Paragraph {index} has enough words to wrap on a narrow screen."))
        .collect::<Vec<_>>()
        .join("\n\n");
    parse(&text, Math::Literal)
}

fn key(block: u32, cell: u32) -> TextKey {
    TextKey {
        turn: TURN,
        part: Part::Answer,
        block,
        cell,
    }
}

#[test]
fn scrolling_with_the_wheel_while_dragging_keeps_and_extends_the_selection() {
    let mut harness = Harness::new(paragraphs(80), 400.0);
    let start = harness.start_of(1);
    harness.press(start);
    assert_eq!(harness.anchor().map(|point| point.key), Some(key(1, 0)));

    harness.wheel(start, 40);

    assert!(
        harness.offset > 1_000.0,
        "the wheel did not scroll during the drag (offset {})",
        harness.offset
    );
    assert_eq!(
        harness.anchor(),
        Some(TextPoint {
            key: key(1, 0),
            offset: 0
        }),
        "scrolling the start of the selection out of view dropped it"
    );
    let focus = harness.focus().expect("the drag has a focus");
    assert!(focus.key.block > 15, "the focus stayed at {focus:?}");

    harness.release(start);
    let copied = harness.selection.copied_text().expect("text is selected");
    assert!(
        copied.starts_with("Paragraph 1 has enough words"),
        "{copied}"
    );
    assert!(copied.contains("\n\nParagraph 2 has"), "{copied}");
    assert!(copied.contains("Paragraph 15 has enough words"), "{copied}");
}

#[test]
fn dragging_past_the_bottom_edge_scrolls_and_keeps_selecting() {
    let mut harness = Harness::new(paragraphs(80), 400.0);
    let start = harness.start_of(0);
    harness.press(start);
    let below = pos2(start.x + 40.0, harness.screen.bottom() + 40.0);
    for _ in 0..30 {
        harness.frame(vec![Event::PointerMoved(below)]);
    }
    assert!(harness.offset > 300.0, "no auto scroll: {}", harness.offset);
    let focus = harness.focus().expect("the drag has a focus");
    assert!(focus.key.block > 8, "the focus stayed at {focus:?}");
    assert_eq!(harness.anchor().map(|point| point.key), Some(key(0, 0)));
}

#[test]
fn a_finished_selection_survives_scrolling_out_of_view() {
    let mut harness = Harness::new(paragraphs(80), 400.0);
    let start = harness.start_of(0);
    let end = harness.start_of(2) + vec2(60.0, 0.0);
    harness.press(start);
    harness.frame(vec![Event::PointerMoved(end)]);
    harness.release(end);
    let before = harness.selection.copied_text().expect("text is selected");
    assert!(before.starts_with("Paragraph 0"), "{before}");

    harness.wheel(pos2(300.0, 200.0), 40);
    assert!(harness.offset > 1_000.0);
    assert_eq!(harness.selection.copied_text(), Some(before));
}

#[test]
fn clicking_outside_any_text_clears_the_selection() {
    let mut harness = Harness::new(paragraphs(3), 600.0);
    let start = harness.start_of(0);
    harness.press(start);
    harness.frame(vec![Event::PointerMoved(harness.start_of(1))]);
    harness.release(harness.start_of(1));
    assert!(harness.selection.copied_text().is_some());

    let empty = pos2(300.0, 580.0);
    harness.press(empty);
    harness.release(empty);
    assert_eq!(harness.selection.copied_text(), None);
}

#[test]
fn copying_keeps_list_markers_table_tabs_and_paragraph_breaks() {
    let source =
        "Intro\n\n- one\n- two\n  - deep\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\n3. third\n\nEnd";
    let mut harness = Harness::new(parse(source, Math::Literal), 1_200.0);
    let last = u32::try_from(harness.document.blocks.len() - 1).expect("a few blocks");
    harness.selection.select(
        TextPoint {
            key: key(0, 0),
            offset: 0,
        },
        TextPoint {
            key: key(last, 0),
            offset: 3,
        },
    );
    harness.frame(Vec::new());
    assert_eq!(
        harness.selection.copied_text().as_deref(),
        Some("Intro\n\n- one\n- two\n  - deep\n\nA\tB\n1\t2\n\n3. third\n\nEnd")
    );

    harness.selection.select(
        TextPoint {
            key: key(1, 0),
            offset: 1,
        },
        TextPoint {
            key: key(2, 0),
            offset: 2,
        },
    );
    harness.frame(Vec::new());
    assert_eq!(harness.selection.copied_text().as_deref(), Some("ne\n- tw"));
}

#[test]
fn a_selection_paints_only_inside_its_range() {
    let start = TextPoint {
        key: key(2, 0),
        offset: 4,
    };
    let end = TextPoint {
        key: key(4, 0),
        offset: 3,
    };
    assert_eq!(selected_chars(start, end, key(1, 0), 10), None);
    assert_eq!(selected_chars(start, end, key(2, 0), 10), Some(4..10));
    assert_eq!(selected_chars(start, end, key(3, 0), 10), Some(0..10));
    assert_eq!(selected_chars(start, end, key(4, 0), 10), Some(0..3));
    assert_eq!(selected_chars(start, end, key(5, 0), 10), None);
    assert_eq!(selected_chars(start, start, key(2, 0), 10), None);
    assert_eq!(selected_chars(start, end, key(2, 0), 2), None);
}

#[test]
fn parts_and_turns_order_like_the_transcript() {
    let answer = TextKey {
        turn: 3,
        part: Part::Answer,
        block: 9,
        cell: 0,
    };
    let thinking = TextKey {
        part: Part::Thinking,
        block: 0,
        ..answer
    };
    let next_prompt = TextKey {
        turn: 4,
        part: Part::Prompt,
        block: 0,
        cell: 0,
    };
    assert!(answer < thinking && thinking < next_prompt);
    assert!(Part::Prompt < Part::PromptFull && Part::Error < Part::Answer);
}

#[test]
fn double_clicks_pick_the_word_under_the_pointer() {
    let text = "hello, world_1  foo";
    assert_eq!(word_at(text, 1), 0..5);
    assert_eq!(word_at(text, 5), 5..6);
    assert_eq!(word_at(text, 9), 7..14);
    assert_eq!(word_at(text, 14), 14..16);
    assert_eq!(word_at(text, 99), 16..19);
    assert_eq!(word_at("", 0), 0..0);
    assert_eq!(word_at("añil ok", 2), 0..4);
}

#[test]
fn the_edge_scroll_speeds_up_with_distance_and_stops_inside() {
    let viewport = Rangef::new(100.0, 500.0);
    assert_eq!(edge_speed(300.0, viewport), 0.0);
    assert!(edge_speed(90.0, viewport) > 0.0);
    assert!(edge_speed(40.0, viewport) > edge_speed(90.0, viewport));
    assert!(edge_speed(520.0, viewport) < 0.0);
    assert_eq!(edge_speed(-10_000.0, viewport), MAX_SCROLL_SPEED);
}

#[test]
fn a_table_wider_than_the_column_scrolls_and_still_copies_every_cell() {
    let header = (0..12)
        .map(|column| format!("Column{column}WithALongName"))
        .collect::<Vec<_>>();
    let row = (0..12)
        .map(|column| format!("value{column}"))
        .collect::<Vec<_>>();
    let source = format!(
        "| {} |\n|{}\n| {} |\n",
        header.join(" | "),
        "---|".repeat(12),
        row.join(" | ")
    );
    let mut harness = Harness::new(parse(&source, Math::Literal), 400.0);
    let cells = harness
        .selection
        .regions
        .iter()
        .filter(|region| region.key.block == 0)
        .count();
    assert_eq!(cells, 24);
    harness.selection.select(
        TextPoint {
            key: key(0, 0),
            offset: 0,
        },
        TextPoint {
            key: key(0, 23),
            offset: 7,
        },
    );
    harness.frame(Vec::new());
    let copied = harness.selection.copied_text().expect("cells are selected");
    let lines: Vec<&str> = copied.lines().collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0].split('\t').count(), 12);
    assert_eq!(lines[1], row.join("\t"));
}

#[test]
fn only_web_and_mail_links_open() {
    for url in [
        "https://example.com",
        "HTTP://example.com",
        "mailto:someone@example.com",
    ] {
        assert!(opens_in_browser(url), "{url} should open");
    }
    for url in [
        "file:///etc/hosts",
        "javascript:alert(1)",
        "vscode://file/tmp",
        "relative/path",
        "",
    ] {
        assert!(!opens_in_browser(url), "{url} must not open");
    }
}

#[test]
fn clicking_a_web_link_opens_it_and_other_schemes_stay_closed() {
    let source = "[docs](https://example.com/docs) and [hosts](file:///etc/hosts)";
    let mut harness = Harness::new(parse(source, Math::Literal), 400.0);
    harness.click(harness.char_at(0, 2));
    assert_eq!(harness.opened, ["https://example.com/docs"]);

    harness.click(harness.char_at(0, 11));
    assert_eq!(
        harness.opened,
        ["https://example.com/docs"],
        "a file: link was opened"
    );
}

#[test]
fn double_and_triple_clicks_select_a_word_then_the_paragraph() {
    let mut harness = Harness::new(
        parse("Alpha bravo charlie.\n\nNext paragraph.", Math::Literal),
        400.0,
    );
    let bravo = harness.char_at(0, 8);
    harness.click(bravo);
    harness.click(bravo);
    assert_eq!(harness.selection.copied_text().as_deref(), Some("bravo"));

    harness.click(bravo);
    assert_eq!(
        harness.selection.copied_text().as_deref(),
        Some("Alpha bravo charlie.")
    );
}
