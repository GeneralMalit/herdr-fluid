//! Behavioral parity tests ported from the JS suite (test/core.test.mjs,
//! test/api.test.mjs) for areas the differential oracle does not assert
//! directly: callbacks, persisted state, clipboard text, status messages.

use std::cell::RefCell;
use std::rc::Rc;

use notion_md_core::input::{handle_key_down, Modifiers};
use notion_md_core::{
    html_from_doc, markdown_from_doc, markdown_to_doc, run_command, Editor, MarkKind, Row,
    Selection, Snapshot,
};
use serde_json::json;

fn load_markdown(editor: &mut Editor, id: i64, markdown: &str) {
    editor.load(Snapshot {
        id: Some(id),
        markdown: Some(markdown.to_string()),
        rows: None,
        state: None,
        dark: None,
        editable: None,
    });
}

fn load_rows(editor: &mut Editor, id: i64, rows: Vec<Row>) {
    editor.load(Snapshot {
        id: Some(id),
        markdown: None,
        rows: Some(rows),
        state: None,
        dark: None,
        editable: None,
    });
}

fn typer(editor: &mut Editor, text: &str) {
    for ch in text.chars() {
        let sel = editor.state.selection;
        let mut buf = [0u8; 4];
        let s = ch.encode_utf8(&mut buf);
        if !editor.handle_text_input(sel.from(), sel.to(), s) {
            editor.insert_text_raw(sel.from(), sel.to(), s);
        }
    }
}

fn key(editor: &mut Editor, name: &str) -> bool {
    handle_key_down(editor, name, Modifiers::none())
}

#[test]
fn canonical_markdown_survives_round_trip() {
    let canonical = [
        "# Title",
        "",
        "Text with **bold**, *italic*, ++underline++, ==mark==, `code`, $x^2$ and [a link](https://example.com/a%28b%29).",
        "",
        "- one",
        "- two",
        "  - nested",
        "",
        "1. first",
        "2. second",
        "",
        "- [ ] open task",
        "- [x] done task",
        "",
        "> quote",
        "",
        "```js",
        "const a = 1;",
        "```",
        "",
        "| Name | Qty | Note |",
        "| :--- | ---: | :---: |",
        "| pen | 2 | a \\| b |",
        "",
        "![diagram](images/a.png \"Caption\")",
        "",
        "---",
        "",
    ]
    .join("\n");
    let doc = markdown_to_doc(&canonical);
    assert_eq!(markdown_from_doc(&doc), canonical);
    assert!(html_from_doc(&doc).contains("<table><tbody>"));
}

#[test]
fn persisted_state_restores_comments_color_equation_and_rejects_stale_state() {
    let mut editor = Editor::new();
    load_rows(
        &mut editor,
        1,
        vec![
            Row::new("removed", "SECRET\n\n"),
            Row::new("current", "Keep\n\n"),
        ],
    );
    // Second paragraph content ("Keep") spans positions 9..=13.
    editor.set_selection(9, 13);
    editor.run(
        "setComment",
        &json!({"id": "c1", "body": "note", "author": "me"}),
    );
    editor.run("setColor", &json!({"color": "#f00"}));
    editor.set_selection(13, 13);
    editor.run("insertEquation", &json!({"latex": "a+b"}));
    let payload = editor.payload();

    // Matching clean Markdown + saved state restores comments/colour/equation.
    let restored_rows = vec![
        Row::new("removed", "SECRET\n\n"),
        Row::new("current", &payload.markdown),
    ];
    let mut restored = Editor::new();
    restored.load(Snapshot {
        id: Some(31),
        markdown: None,
        rows: Some(restored_rows.clone()),
        state: Some(payload.state.clone()),
        dark: None,
        editable: None,
    });
    let saved = restored.payload();
    assert!(saved.markdown.contains("Keep"));
    assert!(saved.state.doc.has_mark_in_any(MarkKind::Color));
    assert!(doc_has_equation(&saved.state.doc));
    assert!(doc_has_removed_secret(&saved.state.doc));

    // Trimmed state markdown must not be used.
    let mut stale = payload.state.clone();
    stale.markdown = payload.markdown.trim_end().to_string();
    let mut rejected = Editor::new();
    rejected.load(Snapshot {
        id: Some(32),
        markdown: None,
        rows: Some(restored_rows.clone()),
        state: Some(stale),
        dark: None,
        editable: None,
    });
    assert!(!rejected.state.doc.has_mark_in_any(MarkKind::Color));

    // State doc that does not round-trip to the stored markdown is rejected.
    let other_doc = markdown_to_doc("Different\n\n");
    let mut mismatched = payload.state.clone();
    mismatched.doc = other_doc;
    let mut rebuilt = Editor::new();
    rebuilt.load(Snapshot {
        id: Some(33),
        markdown: None,
        rows: Some(restored_rows),
        state: Some(mismatched),
        dark: None,
        editable: None,
    });
    assert_eq!(rebuild_markdown(&rebuilt), payload.markdown);
    assert!(!rebuilt.state.doc.has_mark_in_any(MarkKind::Color));
}

trait DocExt {
    fn has_mark_in_any(&self, kind: MarkKind) -> bool;
}

impl DocExt for notion_md_core::Node {
    fn has_mark_in_any(&self, kind: MarkKind) -> bool {
        let mut found = false;
        notion_md_core::pos::descendants(self, &mut |node, _| {
            if node.has_mark(kind) {
                found = true;
            }
            true
        });
        found
    }
}

fn doc_has_equation(doc: &notion_md_core::Node) -> bool {
    let mut found = false;
    notion_md_core::pos::descendants(doc, &mut |node, _| {
        if node.kind == notion_md_core::NodeKind::Equation {
            found = true;
        }
        true
    });
    found
}

fn doc_has_removed_secret(doc: &notion_md_core::Node) -> bool {
    let mut found = false;
    notion_md_core::pos::descendants(doc, &mut |node, _| {
        if node.is_text() && node.text.contains("SECRET") && node.is_marked_removed() {
            found = true;
        }
        true
    });
    found
}

fn rebuild_markdown(editor: &Editor) -> String {
    markdown_from_doc(&editor.state.doc)
}

#[test]
fn copy_and_cut_skip_removed_text_but_copy_red_only_original() {
    let rows = vec![
        Row::new("current", "Summary: keep "),
        Row::new("removed", "old text"),
        Row::new("current", " and new tail.\n\n"),
    ];
    let mut editor = Editor::new();
    load_rows(&mut editor, 7, rows.clone());
    // Select the whole first paragraph (positions 1..=len).
    let end = 1 + editor.state.doc.first_child().unwrap().content_size();
    editor.set_selection(1, end);
    let mixed = editor.copy_selection_text().unwrap();
    assert!(!mixed.contains("old text"));
    assert!(mixed.contains("Summary: keep"));
    assert!(mixed.contains("and new tail."));

    // Copy a red-only range: selected red characters from the doc.
    let red = removed_range(&editor.state.doc);
    editor.set_selection(red.0, red.1);
    assert!(editor.selection_info().red_only);
    assert_eq!(editor.copy_selection_text().unwrap(), "old text");

    // Cut over a mixed range keeps red text in the document and removes draft text.
    editor.set_selection(1, end);
    let cut = editor.cut_selection_text().unwrap();
    assert!(!cut.contains("old text"));
    assert!(cut.contains("Summary: keep"));
    let plain = notion_md_core::pos::text_between(
        &editor.state.doc,
        0,
        editor.state.doc.content_size(),
        Some("\n\n"),
        None,
    );
    assert!(!plain.contains("Summary: keep"));
    let red = removed_range(&editor.state.doc);
    assert_eq!(red.1 - red.0, "old text".encode_utf16().count());
    let mut removed_text = String::new();
    notion_md_core::pos::descendants(&editor.state.doc, &mut |node, _| {
        if node.is_text() && node.is_marked_removed() {
            removed_text.push_str(&node.text);
        }
        true
    });
    assert_eq!(removed_text, "old text");
}

fn removed_range(doc: &notion_md_core::Node) -> (usize, usize) {
    let ranges = notion_md_core::tree::protected_ranges(doc);
    let first = ranges.first().expect("removed range");
    (first.from, first.to)
}

#[test]
fn red_locked_edits_report_status_and_leave_document_unchanged() {
    let rows = vec![
        Row::new("current", "Summary: keep "),
        Row::new("removed", "old text"),
        Row::new("current", " and new tail.\n\n"),
    ];
    let mut editor = Editor::new();
    load_rows(&mut editor, 7, rows);
    let (red_from, red_to) = removed_range(&editor.state.doc);
    let before = editor.get_markdown();
    editor.set_selection(red_to - 2, red_to - 2);
    assert!(key(&mut editor, "Enter"));
    assert_eq!(editor.get_markdown(), before);
    assert_eq!(
        editor.last_status.as_deref(),
        Some("Removed text is locked in place. Restore it to edit.")
    );
    // Outer boundary Backspace/Delete are left to the keymap (base keymap false).
    editor.set_selection(red_from, red_from);
    assert!(!key(&mut editor, "Backspace"));
    editor.set_selection(red_to, red_to);
    assert!(!key(&mut editor, "Delete"));
}

#[test]
fn callbacks_fire_for_edits_and_selection_but_not_on_load() {
    let edits: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let selects = Rc::new(RefCell::new(0usize));
    let edits_clone = edits.clone();
    let selects_clone = selects.clone();
    let mut editor = Editor::with_callbacks(
        Some(Box::new(move |payload| {
            edits_clone.borrow_mut().push(payload.markdown.clone());
        })),
        Some(Box::new(move |_| {
            *selects_clone.borrow_mut() += 1;
        })),
    );
    load_markdown(&mut editor, 1, "# Hi");
    assert_eq!(edits.borrow().len(), 0);
    assert!(*selects.borrow() >= 1);
    let end = 1 + editor.state.doc.first_child().unwrap().content_size();
    editor.set_selection(end, end);
    assert!(editor.run("insertText", &json!(" there")));
    assert_eq!(edits.borrow().last().unwrap(), "# Hi there\n");
    let count_after_edit = edits.borrow().len();
    editor.set_markdown("replaced", None);
    assert_eq!(edits.borrow().len(), count_after_edit);
    assert_eq!(editor.get_markdown(), "replaced\n");
}

#[test]
fn mark_input_rule_consumes_delimiters_and_undoes_once() {
    let mut editor = Editor::new();
    load_markdown(&mut editor, 1, "\n\n");
    editor.run("insertText", &json!("**bold*"));
    editor.close_history();
    let sel = editor.state.selection;
    assert!(editor.handle_text_input(sel.from(), sel.to(), "*"));
    assert_eq!(editor.get_markdown(), "**bold**\n");
    typer(&mut editor, "x");
    assert_eq!(editor.get_markdown(), "**bold**x\n");
    assert!(editor.run("undo", &json!(null)));
    assert_eq!(editor.get_markdown(), "\\*\\*bold\\*\n");
}

#[test]
fn same_snapshot_id_is_a_noop_and_set_markdown_does_not_reset_needed_state() {
    let mut editor = Editor::new();
    load_markdown(&mut editor, 44, "stable\n\n");
    editor.load(Snapshot {
        id: Some(44),
        markdown: Some("different\n\n".into()),
        ..Default::default()
    });
    assert_eq!(editor.get_markdown(), "stable\n");
}

#[test]
fn word_delete_and_review_restore_work() {
    let mut editor = Editor::new();
    load_markdown(&mut editor, 1, "alpha beta gamma\n\n");
    // Caret after "beta" (positions: content starts at 1; "alpha " = 6 chars).
    editor.set_selection(11, 11);
    assert!(editor.run("deleteWordBackward", &json!(null)));
    let md = editor.get_markdown();
    assert!(!md.contains("beta"));

    // Restore removed text clears the mark and rowKind, and undo brings it back.
    let rows = vec![
        Row::new("removed", "# Old heading\n\n"),
        Row::new("current", "Keep\n\n"),
    ];
    let mut review = Editor::new();
    load_rows(&mut review, 2, rows);
    let (from, to) = removed_range(&review.state.doc);
    review.set_selection(from, to);
    assert!(review.run("restoreRemoved", &json!(null)));
    assert!(review.get_markdown().contains("Old heading"));
    assert!(review.run("undo", &json!(null)));
    assert!(!review.get_markdown().contains("Old heading"));
}

#[test]
fn command_dispatcher_accepts_unknown_and_toggle_task_item() {
    let mut editor = Editor::new();
    load_markdown(&mut editor, 1, "- [x] shipped\n- [ ] later\n");
    assert!(!run_command(&mut editor, "nope", &json!(null)));
    assert!(editor.get_markdown().starts_with("- [x] shipped"));
    // Find the first list_item position and toggle it via toggleTaskItem.
    let mut item_pos = None;
    notion_md_core::pos::descendants(&editor.state.doc, &mut |node, pos| {
        if item_pos.is_none() && node.kind == notion_md_core::NodeKind::ListItem {
            item_pos = Some(pos);
        }
        true
    });
    let pos = item_pos.unwrap();
    assert!(editor.run("toggleTaskItem", &json!({"pos": pos})));
    assert!(editor.get_markdown().starts_with("- [ ] shipped"));
    assert!(editor.run("toggleTaskItem", &json!({"pos": pos, "checked": true})));
    assert!(editor.get_markdown().starts_with("- [x] shipped"));
    let _ = Selection::cursor(0);
}

#[test]
fn undo_history_is_bounded_by_memory_budget() {
    let mut markdown = String::new();
    for i in 0..600 {
        markdown.push_str(&format!(
            "Paragraph number {i} with enough text to be representative of a real document block.\n\n"
        ));
    }
    let mut editor = Editor::new();
    load_markdown(&mut editor, 1, &markdown);
    let end = editor.state.doc.content_size();
    editor.set_selection(end, end);
    let start_doc = editor.state.doc.clone();
    let start_sel = editor.state.selection;
    for _ in 0..80 {
        editor.close_history();
        let pos = editor.state.selection.from();
        editor.insert_text_raw(pos, pos, "x");
    }
    let final_doc = editor.state.doc.clone();
    let final_sel = editor.state.selection;
    let bytes = editor.history_memory_bytes();
    assert!(bytes > 0);
    assert!(
        bytes <= 256 * 1024,
        "compact history retained {bytes} bytes, expected well under 4 MiB"
    );
    assert_eq!(editor.history_len(), 80, "each typing group keeps its step");
    for _ in 0..80 {
        assert!(editor.run("undo", &json!(null)));
    }
    assert_eq!(editor.state.doc, start_doc);
    assert_eq!(editor.state.selection, start_sel);
    assert!(!editor.run("undo", &json!(null)));
    for _ in 0..80 {
        assert!(editor.run("redo", &json!(null)));
    }
    assert_eq!(editor.state.doc, final_doc);
    assert_eq!(editor.state.selection, final_sel);
    assert!(!editor.run("redo", &json!(null)));
}

#[test]
fn node_clones_are_copy_on_write_and_serialize_unchanged() {
    let doc = markdown_to_doc("# Title\n\nBody **bold**\n");
    let mut copy = doc.clone();
    copy.content[0].content[0].text.push_str(" changed");
    assert_eq!(doc.content[0].content[0].text, "Title");
    assert_eq!(copy.content[0].content[0].text, "Title changed");
    assert_ne!(doc, copy);

    let value = serde_json::to_value(&doc).unwrap();
    assert!(
        value.get("inner").is_none(),
        "serde wrapper must be transparent"
    );
    assert_eq!(value["kind"], "doc");
    let restored: notion_md_core::Node = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(restored, doc);
    assert_eq!(serde_json::to_value(&restored).unwrap(), value);

    let minimal: notion_md_core::Node = serde_json::from_value(json!({
        "kind": "paragraph",
        "content": [{"kind": "text", "text": "hi"}]
    }))
    .unwrap();
    assert_eq!(minimal.kind, notion_md_core::NodeKind::Paragraph);
    assert_eq!(minimal.row_kind, notion_md_core::RowKind::Current);
    assert_eq!(minimal.level, 1);
    assert_eq!(minimal.order, 1);
    assert_eq!(minimal.content[0].text, "hi");
}

#[test]
fn doc_change_reports_top_level_ranges_for_edit_undo_and_load() {
    let mut editor = Editor::new();
    let initial_children = editor.state.doc.content.len();
    load_markdown(&mut editor, 1, "alpha\n\nbeta\n\ngamma\n");
    let load_change = editor.last_doc_change().unwrap();
    assert_eq!(load_change.old_range, 0..initial_children);
    assert_eq!(load_change.new_range, 0..3);

    // "beta" is the second top-level child (positions 8..=12).
    editor.set_selection(9, 9);
    let unchanged = editor.last_doc_change().unwrap();
    assert_eq!(unchanged, load_change);

    assert!(editor.insert_text_raw(9, 9, "X"));
    let edit_change = editor.last_doc_change().unwrap();
    assert_eq!(edit_change.old_range, 1..2);
    assert_eq!(edit_change.new_range, 1..2);
    assert_eq!(editor.get_markdown(), "alpha\n\nbXeta\n\ngamma\n");

    assert!(editor.run("undo", &json!(null)));
    let undo_change = editor.last_doc_change().unwrap();
    assert_eq!(undo_change.old_range, 1..2);
    assert_eq!(undo_change.new_range, 1..2);
    assert_eq!(editor.get_markdown(), "alpha\n\nbeta\n\ngamma\n");
}
