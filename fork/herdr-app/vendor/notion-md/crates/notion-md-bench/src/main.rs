//! Stable, machine-readable benchmark checkpoints for notion-md.
//!
//! Usage:
//!   cargo run --release -p notion-md-bench -- [DOC_PARAGRAPHS] [LARGE_DOC_PARAGRAPHS]
//!
//! Defaults are 600 and 3000 paragraphs. Every metric is printed as a
//! `key=value` line, so output can be diffed across runs or piped into a
//! report without parsing prose. Only public APIs of `notion-md-core` and the
//! `notion-md-gpui` render model are used.

use std::env;
use std::time::{Duration, Instant};

use notion_md_core::{html_from_doc, markdown_from_doc, markdown_to_doc, Editor, Snapshot};
use notion_md_gpui::model::{build_render_model, update_render_model};

const DEFAULT_PARAGRAPHS: usize = 600;
const DEFAULT_LARGE_PARAGRAPHS: usize = 3000;
const TYPED_CHARS: usize = 2000;
const SEPARATE_GROUPS: usize = 100;
const LARGE_TYPED_CHARS: usize = 200;

/// Deterministic, lightly styled Markdown document with `paragraphs` blocks.
fn sample_doc(paragraphs: usize) -> String {
    let mut md = String::with_capacity(paragraphs * 96);
    for i in 0..paragraphs {
        md.push_str(&format!(
            "Paragraph {i} with **bold**, *italic*, `code`, ==highlight== and a [link](https://example.com).\n\n"
        ));
    }
    md
}

/// Deterministic plain-paragraph Markdown document matching the historical
/// optimization-report baseline text.
fn sample_plain_doc(paragraphs: usize) -> String {
    let mut md = String::with_capacity(paragraphs * 96);
    for i in 0..paragraphs {
        md.push_str(&format!(
            "Paragraph number {i} with enough text to be representative of a real document block.\n\n"
        ));
    }
    md
}

/// Best (minimum) of `runs` timings: closest to steady-state cost, least noise.
fn best_of<F: FnMut()>(runs: usize, mut f: F) -> Duration {
    let mut best = Duration::MAX;
    for _ in 0..runs {
        let start = Instant::now();
        f();
        let elapsed = start.elapsed();
        if elapsed < best {
            best = elapsed;
        }
    }
    best
}

fn emit_ms(key: &str, duration: Duration) {
    println!("{key}={:.3}", duration.as_secs_f64() * 1000.0);
}

fn emit_us(key: &str, duration: Duration) {
    println!("{key}={:.2}", duration.as_secs_f64() * 1_000_000.0);
}

fn emit_value(key: &str, value: impl std::fmt::Display) {
    println!("{key}={value}");
}

/// Type `chars` single characters at `pos`, mirroring the GPUI input path:
/// try an input rule first, then fall back to the in-place hot typing path.
/// All characters are ASCII, so one character is one UTF-16 unit.
fn type_at_end(editor: &mut Editor, mut pos: usize, chars: usize) -> Duration {
    editor.set_selection(pos, pos);
    let start = Instant::now();
    for i in 0..chars {
        let text = char::from(b'a' + (i % 26) as u8).to_string();
        if !editor.handle_text_input(pos, pos, &text) {
            editor.insert_text_raw(pos, pos, &text);
        }
        pos += 1;
    }
    start.elapsed()
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let paragraphs = args
        .first()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(DEFAULT_PARAGRAPHS);
    let large_paragraphs = args
        .get(1)
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(DEFAULT_LARGE_PARAGRAPHS);

    emit_value("bench_version", 1);
    emit_value("doc_paragraphs", paragraphs);

    let md = sample_doc(paragraphs);

    // Codec checkpoints, all on the same document.
    let parse = best_of(5, || {
        let _ = markdown_to_doc(&md);
    });
    emit_ms("parse_ms", parse);

    let doc = markdown_to_doc(&md);
    let serialize = best_of(5, || {
        let _ = markdown_from_doc(&doc);
    });
    emit_ms("serialize_ms", serialize);

    let html = best_of(5, || {
        let _ = html_from_doc(&doc);
    });
    emit_ms("html_ms", html);

    // Plain-paragraph baseline document: comparable with prior optimization
    // report checkpoints.
    let plain_md = sample_plain_doc(paragraphs);
    let plain_parse = best_of(5, || {
        let _ = markdown_to_doc(&plain_md);
    });
    emit_ms("plain_parse_ms", plain_parse);

    let plain_doc = markdown_to_doc(&plain_md);
    let plain_serialize = best_of(5, || {
        let _ = markdown_from_doc(&plain_doc);
    });
    emit_ms("plain_serialize_ms", plain_serialize);

    let plain_html = best_of(5, || {
        let _ = html_from_doc(&plain_doc);
    });
    emit_ms("plain_html_ms", plain_html);

    let mut plain_editor = Editor::new();
    plain_editor.load(Snapshot {
        markdown: Some(plain_md),
        ..Default::default()
    });
    let plain_end = plain_doc.content_size().saturating_sub(1);
    let plain_typing = type_at_end(&mut plain_editor, plain_end, TYPED_CHARS);
    emit_us(
        "plain_typing_us_per_char",
        Duration::from_secs_f64(plain_typing.as_secs_f64() / TYPED_CHARS as f64),
    );

    let plain_model = best_of(20, || {
        let _ = build_render_model(&plain_doc);
    });
    emit_us("plain_render_model_us_per_build", plain_model);

    // 2,000 typed characters in a single undo group at the end of the doc.
    let mut editor = Editor::new();
    editor.load(Snapshot {
        markdown: Some(md.clone()),
        ..Default::default()
    });
    let end = doc.content_size();
    let typing = type_at_end(&mut editor, end.saturating_sub(1), TYPED_CHARS);
    emit_us(
        "typing_us_per_char",
        Duration::from_secs_f64(typing.as_secs_f64() / TYPED_CHARS as f64),
    );

    // 100 separate edit groups: force a fresh undo snapshot each time and
    // read the bounded history counters back through the public API.
    let mut grouped = Editor::new();
    grouped.load(Snapshot {
        markdown: Some(md.clone()),
        ..Default::default()
    });
    let mut pos = end;
    let start = Instant::now();
    for i in 0..SEPARATE_GROUPS {
        grouped.close_history();
        let text = format!("x{i} ");
        grouped.insert_text_raw(pos, pos, &text);
        pos += text.encode_utf16().count();
    }
    emit_ms("separate_groups_ms", start.elapsed());
    emit_value("history_states", grouped.history_len());
    emit_value("history_bytes", grouped.history_memory_bytes());

    // Flattened GPUI render model for the main document.
    let model = best_of(20, || {
        let _ = build_render_model(&doc);
    });
    emit_us("render_model_us_per_build", model);
    emit_value(
        "render_model_builds_per_sec",
        format!("{:.1}", 1.0 / model.as_secs_f64()),
    );

    // Large-document case: render model build and steady-state edit latency.
    let large_md = sample_doc(large_paragraphs);
    let large_doc = markdown_to_doc(&large_md);
    emit_value("large_doc_paragraphs", large_paragraphs);
    let large_model = best_of(5, || {
        let _ = build_render_model(&large_doc);
    });
    emit_us("large_doc_render_model_us_per_build", large_model);

    let mut large_editor = Editor::new();
    large_editor.load(Snapshot {
        markdown: Some(large_md),
        ..Default::default()
    });
    let large_end = large_doc.content_size();
    let large_typing = type_at_end(
        &mut large_editor,
        large_end.saturating_sub(1),
        LARGE_TYPED_CHARS,
    );
    emit_us(
        "large_doc_edit_us_per_char",
        Duration::from_secs_f64(large_typing.as_secs_f64() / LARGE_TYPED_CHARS as f64),
    );

    // Incremental render-model update after a single editor edit on the large
    // document: build the prior model once, then time update_render_model
    // against the current doc and its recorded DocChange.
    let incremental_prev = build_render_model(&large_editor.state.doc);
    let incremental_pos = large_editor.state.doc.content_size().saturating_sub(1);
    large_editor.set_selection(incremental_pos, incremental_pos);
    large_editor.insert_text_raw(incremental_pos, incremental_pos, "z");
    let incremental_change = large_editor
        .last_doc_change()
        .expect("large_doc incremental edit records a change");
    let incremental = best_of(5, || {
        let _ = update_render_model(
            &incremental_prev,
            &large_editor.state.doc,
            incremental_change.clone(),
        );
    });
    emit_us("large_doc_incremental_model_us", incremental);
}
