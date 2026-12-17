//! Block/element deletion regression tests. Expected results were captured
//! from the JavaScript editor's ProseMirror baseKeymap.

use serde_json::Value;

use notion_md_core::input::{handle_key_down, Modifiers};
use notion_md_core::pos::resolve;
use notion_md_core::{Editor, Snapshot};

fn load(markdown: &str) -> Editor {
    let mut editor = Editor::new();
    editor.load(Snapshot {
        id: Some(1),
        markdown: Some(markdown.to_string()),
        rows: None,
        state: None,
        dark: None,
        editable: None,
    });
    editor
}

fn find_pos(editor: &Editor, text: &str, end: bool) -> usize {
    let mut found = None;
    notion_md_core::pos::descendants(&editor.state.doc, &mut |node, pos| {
        if found.is_some() {
            return false;
        }
        if node.is_text() {
            if let Some(i) = node.text.find(text) {
                let prefix = &node.text[..i];
                let index_utf16 = notion_md_core::model::utf16_len(prefix);
                let len_utf16 = notion_md_core::model::utf16_len(text);
                found = Some(pos + index_utf16 + if end { len_utf16 } else { 0 });
            }
        }
        true
    });
    found.unwrap_or_else(|| panic!("missing text: {text}"))
}

fn press(editor: &mut Editor, key: &str) -> bool {
    handle_key_down(editor, key, Modifiers::none())
}

/// Mirrors EditorView::on_backspace/on_delete: the keymap runs first; when it
/// declines, inline edits fall back to deleting the adjacent unit only while
/// the caret is inside a textblock (never across a block boundary).
fn gpu_press(editor: &mut Editor, key: &str) -> bool {
    let handled = press(editor, key);
    if !handled {
        let sel = editor.state.selection;
        if sel.empty() {
            let r = resolve(&editor.state.doc, sel.from());
            if r.parent().is_textblock() {
                if key == "Backspace" && r.parent_offset() > 0 {
                    editor.run("deleteBackward", &Value::Null);
                } else if key == "Delete" && r.parent_offset() < r.parent().content_size() {
                    editor.run("deleteForward", &Value::Null);
                }
            }
        } else {
            editor.delete_range_editable(sel.from(), sel.to());
        }
    }
    handled
}

fn sel(editor: &mut Editor, from: usize, to: usize) {
    editor.set_selection(from, to);
}

fn assert_cursor(editor: &Editor, expected: usize) {
    let s = editor.state.selection;
    assert_eq!((s.from(), s.to()), (expected, expected), "cursor position");
}

fn outline(node: &notion_md_core::Node) -> String {
    if node.is_text() {
        return "text".to_string();
    }
    if node.content.is_empty() {
        return node.kind.name().to_string();
    }
    let kids: Vec<String> = node.content.iter().map(outline).collect();
    format!("{}({})", node.kind.name(), kids.join(","))
}

#[test]
fn block_boundary_backspace_and_delete_join_and_lift() {
    // Paragraphs merge; cursor lands at the join point.
    let mut e = load("First\n\nSecond\n");
    let p = find_pos(&e, "Second", false);
    sel(&mut e, p, p);
    assert!(press(&mut e, "Backspace"));
    assert_eq!(e.get_markdown(), "FirstSecond\n");
    assert_cursor(&e, 6);

    // Heading + paragraph merge into the left block (heading keeps its type).
    let mut e = load("# Head\n\nPara\n");
    let p = find_pos(&e, "Para", false);
    sel(&mut e, p, p);
    assert!(press(&mut e, "Backspace"));
    assert_eq!(e.get_markdown(), "# HeadPara\n");
    assert_cursor(&e, 5);

    let mut e = load("Para\n\n# Head\n");
    let p = find_pos(&e, "Para", true);
    sel(&mut e, p, p);
    assert!(press(&mut e, "Delete"));
    assert_eq!(e.get_markdown(), "ParaHead\n");
    assert_cursor(&e, 5);

    // Paragraph after a blockquote is absorbed inside the blockquote.
    let mut e = load("> Quote\n\nPara\n");
    let p = find_pos(&e, "Para", false);
    sel(&mut e, p, p);
    assert!(press(&mut e, "Backspace"));
    assert_eq!(e.get_markdown(), "> Quote\n>\n> Para\n");
    assert_cursor(&e, 9);

    // Blockquote after a paragraph is unwrapped by lifting its paragraph.
    let mut e = load("Para\n\n> Quote\n");
    let p = find_pos(&e, "Quote", false);
    sel(&mut e, p, p);
    assert!(press(&mut e, "Backspace"));
    assert_eq!(e.get_markdown(), "Para\n\nQuote\n");
    assert_eq!(outline(&e.state.doc), "doc(paragraph(text),paragraph(text))");

    // Paragraph after a list becomes a new list item.
    let mut e = load("- item\n\nPara\n");
    let p = find_pos(&e, "Para", false);
    sel(&mut e, p, p);
    assert!(press(&mut e, "Backspace"));
    assert_eq!(e.get_markdown(), "- item\n- Para\n");

    // List after a paragraph lifts its item out to a paragraph.
    let mut e = load("Para\n\n- item\n");
    let p = find_pos(&e, "item", false);
    sel(&mut e, p, p);
    assert!(press(&mut e, "Backspace"));
    assert_eq!(e.get_markdown(), "Para\n\nitem\n");
    assert_eq!(outline(&e.state.doc), "doc(paragraph(text),paragraph(text))");

    // Heading inline content merges into the previous list item.
    let mut e = load("- item\n\n# Head\n");
    let p = find_pos(&e, "Head", false);
    sel(&mut e, p, p);
    assert!(press(&mut e, "Backspace"));
    assert_eq!(e.get_markdown(), "- itemHead\n");
    assert_eq!(
        outline(&e.state.doc),
        "doc(bullet_list(list_item(paragraph(text))))"
    );

    // Code block merges a following paragraph into its text.
    let mut e = load("```\ncode\n```\n\nPara\n");
    let p = find_pos(&e, "Para", false);
    sel(&mut e, p, p);
    assert!(press(&mut e, "Backspace"));
    assert_eq!(e.get_markdown(), "```\ncodePara\n```\n");

    // Thematic breaks are removed at either side.
    let mut e = load("Para\n\n---\n");
    let p = find_pos(&e, "Para", true);
    sel(&mut e, p, p);
    assert!(press(&mut e, "Delete"));
    assert_eq!(e.get_markdown(), "Para\n");

    let mut e = load("---\n\nPara\n");
    let p = find_pos(&e, "Para", false);
    sel(&mut e, p, p);
    assert!(press(&mut e, "Backspace"));
    assert_eq!(e.get_markdown(), "Para\n");
    assert_cursor(&e, 1);

    // A nested list item's paragraph lifts into its parent item.
    let mut e = load("- one\n  - nested\n");
    let p = find_pos(&e, "nested", false);
    sel(&mut e, p, p);
    assert!(press(&mut e, "Backspace"));
    assert_eq!(e.get_markdown(), "- one\n\n  nested\n");

    // At the start of a single blockquote, Backspace unwraps the blockquote.
    let mut e = load("> quoted\n");
    let p = find_pos(&e, "quoted", false);
    sel(&mut e, p, p);
    assert!(press(&mut e, "Backspace"));
    assert_eq!(e.get_markdown(), "quoted\n");

    // At the start of a document, there is nothing to delete.
    let mut e = load("Para\n");
    let p = find_pos(&e, "Para", false);
    sel(&mut e, p, p);
    assert!(!gpu_press(&mut e, "Backspace"));
    assert_eq!(e.get_markdown(), "Para\n");
}

#[test]
fn empty_list_item_and_selection_deletions_clean_up_containers() {
    // Backspace in an empty second list item removes the item.
    let mut e = load("- one\n- \n");
    let mut empty_pos = None;
    notion_md_core::pos::descendants(&e.state.doc, &mut |node, pos| {
        if node.is_textblock() && node.content_size() == 0 {
            empty_pos = Some(pos + 1);
        }
        true
    });
    let pos = empty_pos.expect("empty list item paragraph");
    sel(&mut e, pos, pos);
    assert!(press(&mut e, "Backspace"));
    assert_eq!(e.get_markdown(), "- one\n");
    assert_cursor(&e, 8);

    // Deleting a selection across two list items merges the remaining text
    // into one item instead of leaving two fragments.
    let mut e = load("- one\n- two\n");
    let from = find_pos(&e, "one", false) + 1;
    let to = find_pos(&e, "two", false) + 2;
    sel(&mut e, from, to);
    assert!(press(&mut e, "Backspace"));
    assert_eq!(e.get_markdown(), "- oo\n");
    assert_eq!(
        outline(&e.state.doc),
        "doc(bullet_list(list_item(paragraph(text))))"
    );

    // Deleting every list item leaves a single empty paragraph.
    let mut e = load("- one\n- two\n");
    let from = find_pos(&e, "one", false);
    let to = find_pos(&e, "two", true);
    sel(&mut e, from, to);
    assert!(press(&mut e, "Backspace"));
    assert_eq!(outline(&e.state.doc), "doc(paragraph)");
    assert_eq!(e.get_markdown(), "\n");
    assert_cursor(&e, 1);

    // Heading through paragraph text leaves the empty heading (join target).
    let mut e = load("# Head\n\nBody\n");
    let from = find_pos(&e, "Head", false);
    let to = find_pos(&e, "Body", true);
    sel(&mut e, from, to);
    assert!(press(&mut e, "Backspace"));
    assert_eq!(outline(&e.state.doc), "doc(heading)");
    assert_cursor(&e, 1);

    // List through following paragraph collapses to one empty paragraph.
    let mut e = load("- one\n\nPara\n");
    let from = find_pos(&e, "one", false);
    let to = find_pos(&e, "Para", true);
    sel(&mut e, from, to);
    assert!(press(&mut e, "Backspace"));
    assert_eq!(outline(&e.state.doc), "doc(paragraph)");
    assert_cursor(&e, 1);

    // Cross-block selection keeps the surrounding blocks and merges at the
    // cut.
    let mut e = load("First\n\nSecond\n\nThird\n");
    let from = find_pos(&e, "First", true);
    let to = find_pos(&e, "Second", true);
    sel(&mut e, from, to);
    assert!(press(&mut e, "Backspace"));
    assert_eq!(e.get_markdown(), "First\n\nThird\n");
    assert_cursor(&e, 6);
}

#[test]
fn table_cell_selections_preserve_table_structure() {
    let md = "| H1 | H2 |\n| --- | --- |\n| C1 | C2 |\n";
    let mut e = load(md);
    let from = find_pos(&e, "C1", false);
    let to = find_pos(&e, "C2", true);
    sel(&mut e, from, to);
    assert!(press(&mut e, "Backspace"));
    assert_eq!(
        outline(&e.state.doc),
        "doc(table(table_row(table_header(paragraph(text)),table_header(paragraph(text))),table_row(table_cell(paragraph),table_cell(paragraph))))"
    );
    assert_eq!(e.get_markdown(), "| H1 | H2 |\n| --- | --- |\n|  |  |\n");

    // Selecting from a cell through content after the table clears the
    // selected cells and removes the following content, keeping the table.
    let mut e = load("| H1 | H2 |\n| --- | --- |\n| C1 | C2 |\n\nOmega\n");
    let from = find_pos(&e, "C1", false);
    let to = find_pos(&e, "Omega", true);
    sel(&mut e, from, to);
    assert!(press(&mut e, "Backspace"));
    assert_eq!(
        outline(&e.state.doc),
        "doc(table(table_row(table_header(paragraph(text)),table_header(paragraph(text))),table_row(table_cell(paragraph),table_cell(paragraph))))"
    );
    assert_eq!(e.get_markdown(), "| H1 | H2 |\n| --- | --- |\n|  |  |\n");

    // Selecting from a paragraph before the table into a cell clears the
    // selected cell text without dropping cells or rows.
    let mut e = load("Alpha\n\n| H1 | H2 |\n| --- | --- |\n| C1 | C2 |\n");
    let from = find_pos(&e, "Alpha", false);
    let to = find_pos(&e, "C1", true);
    sel(&mut e, from, to);
    assert!(press(&mut e, "Backspace"));
    assert_eq!(
        outline(&e.state.doc),
        "doc(paragraph,table(table_row(table_header(paragraph),table_header(paragraph)),table_row(table_cell(paragraph),table_cell(paragraph(text)))))"
    );

    // Selecting across table rows clears the cells and keeps both rows.
    let mut e = load("| H1 | H2 |\n| --- | --- |\n| C1 | C2 |\n| D1 | D2 |\n");
    let from = find_pos(&e, "C1", false);
    let to = find_pos(&e, "D2", true);
    sel(&mut e, from, to);
    assert!(press(&mut e, "Backspace"));
    assert_eq!(
        outline(&e.state.doc),
        "doc(table(table_row(table_header(paragraph(text)),table_header(paragraph(text))),table_row(table_cell(paragraph),table_cell(paragraph)),table_row(table_cell(paragraph),table_cell(paragraph))))"
    );

    // Selecting across the whole document (including the table) collapses to
    // an empty paragraph.
    let mut e = load("Alpha\n\n| H1 | H2 |\n| --- | --- |\n| C1 | C2 |\n\nOmega\n");
    let from = find_pos(&e, "Alpha", false);
    let to = find_pos(&e, "Omega", true);
    sel(&mut e, from, to);
    assert!(press(&mut e, "Backspace"));
    assert_eq!(outline(&e.state.doc), "doc(paragraph)");
    assert_eq!(e.get_markdown(), "\n");
}

#[test]
fn gpu_fallback_deletes_graphemes_and_inline_atoms_without_crossing_blocks() {
    // Surrogate pair emoji deletes as one grapheme.
    let mut e = load("a😀b\n");
    let pos = 4; // after the emoji (UTF-16 offsets)
    sel(&mut e, pos, pos);
    gpu_press(&mut e, "Backspace");
    assert_eq!(e.get_markdown(), "ab\n");

    let mut e = load("a😀b\n");
    sel(&mut e, 2, 2);
    gpu_press(&mut e, "Delete");
    assert_eq!(e.get_markdown(), "ab\n");

    // Combined emoji sequence and combining marks.
    let mut e = load("x👨‍👩‍👧‍👦y\n");
    let end = find_pos(&e, "y", false);
    sel(&mut e, end, end);
    gpu_press(&mut e, "Backspace");
    assert_eq!(e.get_markdown(), "xy\n");

    let mut e = load("xe\u{301}y\n");
    let end = find_pos(&e, "y", false);
    sel(&mut e, end, end);
    gpu_press(&mut e, "Backspace");
    assert_eq!(e.get_markdown(), "xy\n");

    // Inline image/equation atoms delete like a single character.
    let mut e = load("Before ![pic](https://example.com/a.png) after\n");
    let mut image_pos = None;
    notion_md_core::pos::descendants(&e.state.doc, &mut |node, pos| {
        if node.kind == notion_md_core::NodeKind::Image {
            image_pos = Some(pos);
        }
        true
    });
    let p = image_pos.unwrap();
    sel(&mut e, p + 1, p + 1);
    gpu_press(&mut e, "Backspace");
    assert_eq!(e.get_markdown(), "Before  after\n");

    let mut e = load("x $a+b$ y\n");
    let mut eq_pos = None;
    notion_md_core::pos::descendants(&e.state.doc, &mut |node, pos| {
        if node.kind == notion_md_core::NodeKind::Equation {
            eq_pos = Some(pos);
        }
        true
    });
    let p = eq_pos.unwrap();
    sel(&mut e, p, p);
    gpu_press(&mut e, "Delete");
    assert_eq!(e.get_markdown(), "x  y\n");

    // At a block boundary, the fallback must not delete structural tokens.
    let mut e = load("Para\n");
    sel(&mut e, 1, 1);
    gpu_press(&mut e, "Backspace");
    assert_eq!(e.get_markdown(), "Para\n");
    assert_cursor(&mut e, 1);

    let end = find_pos(&e, "Para", true);
    sel(&mut e, end, end);
    gpu_press(&mut e, "Delete");
    assert_eq!(e.get_markdown(), "Para\n");
    assert_cursor(&mut e, end);
}

#[test]
fn deleting_before_or_after_a_table_selects_then_removes_it() {
    let md = "| H1 | H2 |\n| --- | --- |\n| C1 | C2 |\n\nAfter\n";
    let mut e = load(md);
    let p = find_pos(&e, "After", false);
    sel(&mut e, p, p);
    // First Backspace selects the table block.
    assert!(press(&mut e, "Backspace"));
    assert_eq!(e.get_markdown(), md);
    let s = e.state.selection;
    assert!(!s.empty());
    // Second Backspace deletes the selected table.
    assert!(press(&mut e, "Backspace"));
    assert_eq!(e.get_markdown(), "After\n");
    assert_eq!(outline(&e.state.doc), "doc(paragraph(text))");

    let md2 = "Before\n\n| H1 | H2 |\n| --- | --- |\n| C1 | C2 |\n";
    let mut e = load(md2);
    let p = find_pos(&e, "Before", true);
    sel(&mut e, p, p);
    assert!(press(&mut e, "Delete"));
    assert_eq!(e.get_markdown(), md2);
    assert!(!e.state.selection.empty());
    assert!(press(&mut e, "Delete"));
    assert_eq!(e.get_markdown(), "Before\n");
    assert_eq!(outline(&e.state.doc), "doc(paragraph(text))");
}
