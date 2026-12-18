//! Focused coverage for Notion-style editing primitives used by the GPUI editor.

use serde_json::Value;

use notion_md_core::input::{handle_key_down, Modifiers};
use notion_md_core::pos::{descendants, resolve};
use notion_md_core::{commands, Editor, Node, NodeKind, Snapshot};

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
    descendants(&editor.state.doc, &mut |node, pos| {
        if found.is_some() {
            return false;
        }
        if node.is_text() {
            if let Some(i) = node.text.find(text) {
                let prefix = &node.text[..i];
                let index = notion_md_core::model::utf16_len(prefix);
                let len = notion_md_core::model::utf16_len(text);
                found = Some(pos + index + if end { len } else { 0 });
            }
        }
        true
    });
    found.unwrap_or_else(|| panic!("missing text: {text}"))
}

fn outline(node: &Node) -> String {
    if node.is_text() {
        return "text".to_string();
    }
    if node.content.is_empty() {
        return node.kind.name().to_string();
    }
    let kids: Vec<String> = node.content.iter().map(outline).collect();
    format!("{}({})", node.kind.name(), kids.join(","))
}

fn assert_cursor(editor: &Editor, expected: usize) {
    let s = editor.state.selection;
    assert_eq!((s.from(), s.to()), (expected, expected), "cursor position");
}

#[test]
fn append_paragraph_appends_or_reuses_trailing_empty_paragraph() {
    let cases = [
        "First\n",
        "# Head\n",
        "```\ncode\n```\n",
        "- one\n- two\n",
        "> Quote\n",
        "---\n",
        "| H1 | H2 |\n| --- | --- |\n| C1 | C2 |\n",
    ];
    for md in cases {
        let mut e = load(md);
        let trailing_empty = matches!(e.state.doc.last_child(), Some(n) if n.kind == NodeKind::Paragraph && n.content_size() == 0);
        let expected_len = e.state.doc.content.len() + usize::from(!trailing_empty);

        assert!(e.run("appendParagraph", &Value::Null), "{md}");
        let doc = &e.state.doc;
        assert_eq!(doc.content.len(), expected_len, "{md}");
        let last = doc.last_child().expect("last child");
        assert_eq!(last.kind, NodeKind::Paragraph, "{md}: {}", outline(doc));
        assert_eq!(last.content_size(), 0, "{md}");
        let caret = e.state.selection.from();
        assert_eq!(caret, doc.content_size() - 1, "{md}");
        assert_eq!(resolve(doc, caret).parent().kind, NodeKind::Paragraph, "{md}");
        assert_eq!(resolve(doc, caret).parent_offset(), 0, "{md}");

        // A second call reuses the trailing empty paragraph.
        assert!(e.run("appendParagraph", &Value::Null), "{md}");
        assert_eq!(e.state.doc.content.len(), expected_len, "{md}");
        assert_eq!(e.state.selection.from(), caret, "{md}");

        // The public helper takes the same path.
        assert!(commands::append_paragraph(&mut e), "{md}");
        assert_eq!(e.state.doc.content.len(), expected_len, "{md}");
    }
}

#[test]
fn shift_enter_in_code_block_uses_text_newline_not_hard_break() {
    let code = "```rust\nlet a = 1;\n```\n";
    for shift in [true, false] {
        let mut e = load(code);
        let p = find_pos(&e, "let a = 1;", true);
        e.set_selection(p, p);
        let mods = if shift {
            Modifiers::shift()
        } else {
            Modifiers::none()
        };
        assert!(handle_key_down(&mut e, "Enter", mods));
        let mut texts = Vec::new();
        let mut has_hard_break = false;
        descendants(&e.state.doc, &mut |node, _| {
            if node.kind == NodeKind::HardBreak {
                has_hard_break = true;
            }
            if node.is_text() {
                texts.push(node.text.clone());
            }
            true
        });
        assert!(!has_hard_break, "shift={shift}");
        let code_text = texts.join("");
        assert_eq!(code_text, "let a = 1;\n", "shift={shift}");
        assert_cursor(&e, p + 1);
    }

    // Other textblocks still insert a hard_break node.
    let mut e = load("abc\n");
    let p = find_pos(&e, "abc", true);
    e.set_selection(p, p);
    assert!(handle_key_down(&mut e, "Enter", Modifiers::shift()));
    let mut has_hard_break = false;
    descendants(&e.state.doc, &mut |node, _| {
        if node.kind == NodeKind::HardBreak {
            has_hard_break = true;
        }
        true
    });
    assert!(has_hard_break, "paragraph Shift+Enter must keep hard_break");
}

#[test]
fn backspace_merges_top_level_textblocks_and_removes_empty_current() {
    let mut e = load("First\n\nSecond\n");
    let p = find_pos(&e, "Second", false);
    e.set_selection(p, p);
    assert!(handle_key_down(&mut e, "Backspace", Modifiers::none()));
    assert_eq!(e.get_markdown(), "FirstSecond\n");
    assert_cursor(&e, 6);

    // Heading stays the merge target.
    let mut e = load("# Head\n\nPara\n");
    let p = find_pos(&e, "Para", false);
    e.set_selection(p, p);
    assert!(handle_key_down(&mut e, "Backspace", Modifiers::none()));
    assert_eq!(e.get_markdown(), "# HeadPara\n");
    assert_cursor(&e, 5);

    // An empty trailing top-level textblock is removed; the caret lands at
    // the end of the previous block's content.
    let mut e = load("First\n");
    assert!(e.run("appendParagraph", &Value::Null));
    assert!(handle_key_down(&mut e, "Backspace", Modifiers::none()));
    assert_eq!(e.get_markdown(), "First\n");
    assert_eq!(outline(&e.state.doc), "doc(paragraph(text))");
    assert_cursor(&e, 6);

    // A nonempty block following an empty heading merges into that heading.
    let mut e = load("#\n\nTail\n");
    assert_eq!(outline(&e.state.doc), "doc(heading,paragraph(text))", "parse shape");
    let p = find_pos(&e, "Tail", false);
    e.set_selection(p, p);
    assert!(handle_key_down(&mut e, "Backspace", Modifiers::none()));
    assert_eq!(outline(&e.state.doc), "doc(heading(text))");
    assert_eq!(e.get_markdown(), "# Tail\n");
    // Join point is the end of the previous (empty) heading's content.
    assert_cursor(&e, 1);
}

#[test]
fn move_block_reorders_top_level_blocks_with_undo() {
    let mut e = load("# One\n\nTwo\n\nThree\n");
    let p = find_pos(&e, "Two", false);
    e.set_selection(p, p);
    assert!(e.run("moveBlock", &serde_json::json!({ "direction": 1 })));
    assert_eq!(e.get_markdown(), "# One\n\nThree\n\nTwo\n");
    let caret = e.state.selection.from();
    assert_eq!(
        resolve(&e.state.doc, caret).parent().text_content(),
        "Two",
        "caret follows the moved block"
    );
    assert!(e.run("undo", &Value::Null));
    assert_eq!(e.get_markdown(), "# One\n\nTwo\n\nThree\n");

    assert!(e.run("moveBlock", &serde_json::json!({ "direction": -1 })));
    assert_eq!(e.get_markdown(), "Two\n\n# One\n\nThree\n");
}

#[test]
fn move_block_accepts_explicit_from_to_and_after() {
    let mut e = load("A\n\nB\n\nC\n");
    // Move C before A.
    assert!(e.run("moveBlock", &serde_json::json!({ "from": 6, "to": 0, "after": false })));
    assert_eq!(e.get_markdown(), "C\n\nA\n\nB\n");
    // Move C (now first) after B (the last block).
    let b_start = 6;
    assert!(e.run("moveBlock", &serde_json::json!({ "from": 0, "to": b_start, "after": true })));
    assert_eq!(e.get_markdown(), "A\n\nB\n\nC\n");
    // No-op when dropping on itself.
    assert!(!e.run("moveBlock", &serde_json::json!({ "from": 0, "to": 0, "after": false })));
}

#[test]
fn insert_block_after_creates_and_selects_empty_paragraph() {
    let mut e = load("# Head\n\nBody\n");
    assert!(e.run("insertBlockAfter", &serde_json::json!({ "pos": 0 })));
    assert_eq!(outline(&e.state.doc), "doc(heading(text),paragraph,paragraph(text))");
    let caret = e.state.selection.from();
    assert_eq!(resolve(&e.state.doc, caret).parent().kind, NodeKind::Paragraph);
    assert_eq!(resolve(&e.state.doc, caret).parent().content_size(), 0);
}

#[test]
fn move_block_moves_individual_list_items() {
    let mut e = load("- [ ] One\n- [x] Two\n- [ ] Three\n");
    let mut items = Vec::new();
    descendants(&e.state.doc, &mut |node, pos| {
        if node.kind == NodeKind::ListItem {
            items.push(pos);
        }
        true
    });
    assert_eq!(items.len(), 3);
    let p = find_pos(&e, "Two", false);
    e.set_selection(p, p);
    assert!(e.run("moveBlock", &serde_json::json!({ "direction": -1 })));
    assert_eq!(
        e.get_markdown(),
        "- [x] Two\n- [ ] One\n- [ ] Three\n"
    );
    assert_eq!(
        resolve(&e.state.doc, e.state.selection.from()).parent().text_content(),
        "Two"
    );
    assert!(e.run("undo", &Value::Null));
    assert_eq!(
        e.get_markdown(),
        "- [ ] One\n- [x] Two\n- [ ] Three\n"
    );
    // Explicit sibling move by list item start positions: move item 3 before item 1.
    assert!(e.run(
        "moveBlock",
        &serde_json::json!({ "from": items[2], "to": items[0], "after": false })
    ));
    assert_eq!(
        e.get_markdown(),
        "- [ ] Three\n- [ ] One\n- [x] Two\n"
    );
}

#[test]
fn turn_into_paragraph_lifts_list_item_and_quote() {
    let mut e = load("- one\n- two\n");
    let p = find_pos(&e, "one", false);
    e.set_selection(p, p);
    assert!(e.run("turnInto", &Value::String("paragraph".into())));
    assert_eq!(e.get_markdown(), "one\n\n- two\n");

    let mut e = load("> quoted\n");
    let p = find_pos(&e, "quoted", false);
    e.set_selection(p, p);
    assert!(e.run("turnInto", &Value::String("paragraph".into())));
    assert_eq!(e.get_markdown(), "quoted\n");
}

#[test]
fn backspace_into_code_block_flattens_inline_atoms() {
    for line in [
        "Before ![pic](https://x/a.png) after",
        "Before $a+b$ after",
        "Before  \nafter",
    ] {
        let md = format!("```\ncode\n```\n\n{line}\n");
        let mut e = load(&md);
        let p = find_pos(&e, "Before", false);
        e.set_selection(p, p);
        assert!(handle_key_down(&mut e, "Backspace", Modifiers::none()), "{line}");
        let first = &e.state.doc.content[0];
        assert_eq!(first.kind, NodeKind::CodeBlock, "{line}");
        assert!(
            first.content.iter().all(|n| n.kind == NodeKind::Text),
            "{line}: code block must contain only text, got {}",
            outline(&e.state.doc)
        );
        assert!(first.text_content().contains("codeBefore"), "{line}");
    }
}

#[test]
fn backspace_at_first_body_bullet_lifts_out_of_list_after_title() {
    let mut e = load("- one\n- two\n");
    e.prepend_page_title("Title");
    let p = find_pos(&e, "one", false);
    e.set_selection(p, p);
    assert!(handle_key_down(&mut e, "Backspace", Modifiers::none()));
    assert_eq!(
        outline(&e.state.doc),
        "doc(heading(text),paragraph(text),bullet_list(list_item(paragraph(text))))"
    );
    assert_eq!(e.get_markdown(), "# Title\n\none\n\n- two\n");
}

#[test]
fn delete_block_removes_list_items_and_empty_wrappers() {
    let mut e = load("- one\n- two\n");
    let mut items = Vec::new();
    descendants(&e.state.doc, &mut |node, pos| {
        if node.kind == NodeKind::ListItem {
            items.push(pos);
        }
        true
    });
    assert!(e.run("deleteBlock", &serde_json::json!({ "pos": items[0] })));
    assert_eq!(e.get_markdown(), "- two\n");
    e.close_history();
    // Removing the last item removes the whole wrapper and keeps a paragraph.
    let mut after_items = Vec::new();
    descendants(&e.state.doc, &mut |node, pos| {
        if node.kind == NodeKind::ListItem {
            after_items.push(pos);
        }
        true
    });
    assert!(e.run("deleteBlock", &serde_json::json!({ "pos": after_items[0] })));
    assert_eq!(outline(&e.state.doc), "doc(paragraph)");
    assert!(e.run("undo", &Value::Null));
    assert_eq!(e.get_markdown(), "- two\n");
}

#[test]
fn duplicate_and_paste_block_append_below_selected_sibling() {
    let mut e = load("- one\n- two\n");
    let mut items = Vec::new();
    descendants(&e.state.doc, &mut |node, pos| {
        if node.kind == NodeKind::ListItem {
            items.push(pos);
        }
        true
    });
    assert!(e.run("duplicateBlock", &serde_json::json!({ "pos": items[0] })));
    assert_eq!(e.get_markdown(), "- one\n- one\n- two\n");
    let mut items = Vec::new();
    descendants(&e.state.doc, &mut |node, pos| {
        if node.kind == NodeKind::ListItem {
            items.push(pos);
        }
        true
    });
    assert!(e.run(
        "pasteBlockAfter",
        &serde_json::json!({ "pos": items[0], "markdown": "- three\n" })
    ));
    assert_eq!(e.get_markdown(), "- one\n- three\n- one\n- two\n");
}

#[test]
fn block_markdown_serializes_the_movable_sibling() {
    let e = load("- one\n- two\n");
    let mut items = Vec::new();
    descendants(&e.state.doc, &mut |node, pos| {
        if node.kind == NodeKind::ListItem {
            items.push(pos);
        }
        true
    });
    assert_eq!(
        notion_md_core::commands::block_markdown_at(&e.state.doc, items[1]).as_deref(),
        Some("- two\n")
    );
}

#[test]
fn insert_block_after_list_item_adds_sibling_item() {
    let mut e = load("- [ ] One\n- [x] Two\n");
    let mut items = Vec::new();
    descendants(&e.state.doc, &mut |node, pos| {
        if node.kind == NodeKind::ListItem {
            items.push(pos);
        }
        true
    });
    assert!(e.run("insertBlockAfter", &serde_json::json!({ "pos": items[0] })));
    assert_eq!(
        outline(&e.state.doc),
        "doc(bullet_list(list_item(paragraph(text)),list_item(paragraph),list_item(paragraph(text))))"
    );
    assert_eq!(resolve(&e.state.doc, e.state.selection.from()).parent().kind, NodeKind::Paragraph);
    assert_eq!(resolve(&e.state.doc, e.state.selection.from()).parent().content_size(), 0);
}
