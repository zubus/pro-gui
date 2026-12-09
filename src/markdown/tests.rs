use super::*;

fn text_of(block: &Block) -> &str {
    match &block.kind {
        BlockKind::Text { rich, .. } => &rich.text,
        BlockKind::Code { code, .. } => code,
        BlockKind::Math(math) => math,
        BlockKind::Table(_) | BlockKind::Rule => "",
    }
}

fn role_of(block: &Block) -> Option<Role> {
    match &block.kind {
        BlockKind::Text { role, .. } => Some(*role),
        _ => None,
    }
}

fn rich_of(block: &Block) -> &Rich {
    match &block.kind {
        BlockKind::Text { rich, .. } => rich,
        other => panic!("expected a text block, got {other:?}"),
    }
}

fn styled(rich: &Rich, wanted: impl Fn(&Style) -> bool) -> Vec<&str> {
    rich.spans
        .iter()
        .filter(|span| wanted(&span.style))
        .map(|span| &rich.text[span.range.clone()])
        .collect()
}

#[test]
fn a_pipe_table_becomes_a_grid_instead_of_raw_pipes() {
    let source = "## Baseline\n\n\
        | Criterion | Baseline | Key Gaps Found |\n\
        |---|---:|---|\n\
        | Visual Design & Polish | 7.5/10 | Invisible tracks (`surface` on `surface`) |\n\
        | **Usability** | 8.0/10 | No peek<br>on rows |\n";
    let document = parse(source, Math::Render);

    let BlockKind::Table(table) = &document.blocks[1].kind else {
        panic!("expected a table, got {:?}", document.blocks[1].kind);
    };
    assert_eq!(
        table.alignments,
        vec![CellAlign::Left, CellAlign::Right, CellAlign::Left]
    );
    assert_eq!(table.columns(), 3);
    assert_eq!(table.rows.len(), 3);
    let cells: Vec<Vec<&str>> = table
        .rows
        .iter()
        .map(|row| row.iter().map(|cell| &*cell.text).collect())
        .collect();
    assert_eq!(cells[0], ["Criterion", "Baseline", "Key Gaps Found"]);
    assert_eq!(
        cells[1],
        [
            "Visual Design & Polish",
            "7.5/10",
            "Invisible tracks (surface on surface)"
        ]
    );
    assert_eq!(cells[2], ["Usability", "8.0/10", "No peek\non rows"]);
    assert_eq!(
        styled(&table.rows[1][2], |style| style.marks.contains(Marks::CODE)),
        ["surface", "surface"]
    );
    assert_eq!(
        styled(&table.rows[2][0], |style| style
            .marks
            .contains(Marks::STRONG)),
        ["Usability"]
    );
    assert!(
        !document
            .blocks
            .iter()
            .any(|block| text_of(block).contains('|'))
    );
}

#[test]
fn a_quote_keeps_its_depth_and_shows_emphasis_without_asterisks() {
    let source = "> **Important Note on Language:** Although the prompt mentions \
        *\"plain, everyday English\"*, this is a **Spanish-only** product.";
    let document = parse(source, Math::Render);

    assert_eq!(document.blocks.len(), 1);
    let block = &document.blocks[0];
    assert_eq!(block.quote, 1);
    let rich = rich_of(block);
    assert!(!rich.text.contains('*'), "asterisks leaked: {}", rich.text);
    assert_eq!(
        styled(rich, |style| style.marks.contains(Marks::STRONG)),
        ["Important Note on Language:", "Spanish-only"]
    );
    assert_eq!(
        styled(rich, |style| style.marks.contains(Marks::EMPHASIS)),
        ["\"plain, everyday English\""]
    );
}

#[test]
fn nested_lists_keep_their_depth_numbers_and_tight_spacing() {
    let source = "Steps:\n\n3. first\n4. second\n   - nested a\n   - nested b\n5. third\n\nAfter.";
    let document = parse(source, Math::Render);
    let summary: Vec<(&str, u8, Option<Marker>, Gap)> = document
        .blocks
        .iter()
        .map(|block| (text_of(block), block.depth, block.marker, block.gap))
        .collect();
    assert_eq!(
        summary,
        [
            ("Steps:", 0, None, Gap::None),
            ("first", 1, Some(Marker::Number(3)), Gap::Paragraph),
            ("second", 1, Some(Marker::Number(4)), Gap::Tight),
            ("nested a", 2, Some(Marker::Bullet), Gap::Tight),
            ("nested b", 2, Some(Marker::Bullet), Gap::Tight),
            ("third", 1, Some(Marker::Number(5)), Gap::Tight),
            ("After.", 0, None, Gap::Paragraph),
        ]
    );
}

#[test]
fn loose_items_and_task_items_keep_their_markers() {
    let document = parse("- [x] done\n\n- [ ] open\n", Math::Render);
    let markers: Vec<_> = document
        .blocks
        .iter()
        .map(|block| (text_of(block), block.marker, block.gap))
        .collect();
    assert_eq!(
        markers,
        [
            ("done", Some(Marker::Task(true)), Gap::None),
            ("open", Some(Marker::Task(false)), Gap::Paragraph),
        ]
    );
    assert_eq!(Marker::Task(true).copy_prefix(), "- [x] ");
    assert_eq!(Marker::Number(12).copy_prefix(), "12. ");
}

#[test]
fn an_empty_item_still_shows_its_bullet() {
    let document = parse("- \n- next\n", Math::Render);
    assert_eq!(document.blocks.len(), 2);
    assert_eq!(document.blocks[0].marker, Some(Marker::Bullet));
    assert_eq!(text_of(&document.blocks[0]), "");
}

#[test]
fn headings_and_bold_lines_get_section_spacing() {
    let document = parse(
        "# Title\n\nIntro text.\n\n**Executive Summary**\n\nBody.",
        Math::Render,
    );
    let summary: Vec<(Option<Role>, Gap)> = document
        .blocks
        .iter()
        .map(|block| (role_of(block), block.gap))
        .collect();
    assert_eq!(
        summary,
        [
            (Some(Role::Heading(1)), Gap::None),
            (Some(Role::Body), Gap::AfterHeading),
            (Some(Role::Title), Gap::Section),
            (Some(Role::Body), Gap::AfterHeading),
        ]
    );
}

#[test]
fn a_bold_lead_in_is_not_a_title() {
    let document = parse("**Note:** read this.", Math::Render);
    assert_eq!(role_of(&document.blocks[0]), Some(Role::Body));
    let document = parse("- **Only bold**", Math::Render);
    assert_eq!(role_of(&document.blocks[0]), Some(Role::Body));
}

#[test]
fn single_newlines_stay_line_breaks() {
    let document = parse("line one\nline two\n\nnext paragraph", Math::Render);
    assert_eq!(text_of(&document.blocks[0]), "line one\nline two");
    assert_eq!(text_of(&document.blocks[1]), "next paragraph");
}

#[test]
fn fenced_code_keeps_its_language_and_exact_text() {
    let document = parse(
        "```rust\nfn main() {\n    let x = 1;\n}\n```\n",
        Math::Render,
    );
    assert_eq!(
        document.blocks[0].kind,
        BlockKind::Code {
            language: "rust".to_owned(),
            code: Arc::from("fn main() {\n    let x = 1;\n}"),
        }
    );
}

#[test]
fn an_unclosed_fence_while_streaming_is_still_code() {
    let document = parse("Intro\n\n```python\nprint('partial')\n", Math::Render);
    assert_eq!(text_of(&document.blocks[1]), "print('partial')");
    assert!(matches!(document.blocks[1].kind, BlockKind::Code { .. }));
}

#[test]
fn bracket_math_outside_fences_becomes_a_math_block() {
    let source = "Energy:\n\n\\[\nE = mc^2\n\\]\n\nThen\n\n```\n\\[\nnot math\n\\]\n```\n";
    let document = parse(source, Math::Render);
    let kinds: Vec<_> = document
        .blocks
        .iter()
        .map(|block| match &block.kind {
            BlockKind::Math(math) => format!("math:{math}"),
            BlockKind::Code { code, .. } => format!("code:{code}"),
            other => format!(
                "text:{}",
                text_of(&Block {
                    kind: other.clone(),
                    depth: 0,
                    quote: 0,
                    marker: None,
                    gap: Gap::None
                })
            ),
        })
        .collect();
    assert_eq!(
        kinds,
        [
            "text:Energy:",
            "math:E = mc^2",
            "text:Then",
            "code:\\[\nnot math\n\\]",
        ]
    );
    assert_eq!(document.blocks[1].gap, Gap::Paragraph);

    let without = parse("\\[\nx\n\\]", Math::Literal);
    assert!(
        without
            .blocks
            .iter()
            .all(|block| !matches!(block.kind, BlockKind::Math(_)))
    );
}

#[test]
fn dollar_math_renders_as_code_or_its_own_block() {
    let document = parse(
        "Cost is $O(n^2)$ here.\n\n$$\na^2 + b^2\n$$\n\nPrices: $5 and $10.",
        Math::Render,
    );
    let first = rich_of(&document.blocks[0]);
    assert_eq!(&*first.text, "Cost is O(n^2) here.");
    assert_eq!(
        styled(first, |style| style.marks.contains(Marks::CODE)),
        ["O(n^2)"]
    );
    assert_eq!(
        document.blocks[1].kind,
        BlockKind::Math(Arc::from("a^2 + b^2"))
    );
    assert_eq!(text_of(&document.blocks[2]), "Prices: $5 and $10.");
}

#[test]
fn links_show_their_text_and_keep_the_target() {
    let document = parse(
        "See [the docs](https://example.com/docs) and <https://a.b/c>.",
        Math::Render,
    );
    let rich = rich_of(&document.blocks[0]);
    assert_eq!(&*rich.text, "See the docs and https://a.b/c.");
    let docs = rich.text.find("docs").expect("link text is present");
    assert_eq!(rich.link_at(docs), Some("https://example.com/docs"));
    let auto = rich.text.find("a.b").expect("autolink text is present");
    assert_eq!(rich.link_at(auto), Some("https://a.b/c"));
    assert_eq!(rich.link_at(0), None);
}

#[test]
fn rules_and_strikethrough_are_recognised() {
    let document = parse("above\n\n---\n\n~~gone~~ kept", Math::Render);
    assert_eq!(document.blocks[1].kind, BlockKind::Rule);
    let rich = rich_of(&document.blocks[2]);
    assert_eq!(
        styled(rich, |style| style.marks.contains(Marks::STRIKE)),
        ["gone"]
    );
}

#[test]
fn spans_cover_the_text_without_gaps_or_overlaps() {
    let source = "Mix **bold *both* bold** and `code` with [link](u) end\n";
    let rich = rich_of(&parse(source, Math::Render).blocks[0]).clone();
    let mut cursor = 0;
    for span in &rich.spans {
        assert_eq!(span.range.start, cursor, "spans: {:?}", rich.spans);
        assert!(span.range.end > span.range.start);
        cursor = span.range.end;
    }
    assert_eq!(cursor, rich.text.len());
    assert_eq!(
        styled(&rich, |style| style
            .marks
            .contains(Marks::STRONG | Marks::EMPHASIS)),
        ["both"]
    );
}

#[test]
fn empty_and_whitespace_input_has_no_blocks() {
    assert_eq!(parse("", Math::Render).blocks, Vec::<Block>::new());
    assert_eq!(parse("\n\n   \n", Math::Render).blocks, Vec::<Block>::new());
}
