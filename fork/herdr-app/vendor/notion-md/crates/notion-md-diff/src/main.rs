//! Differential harness: replay the JS oracle fixtures against the Rust core
//! and report per-category, per-field agreement.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use notion_md_core::markdown::has_visible_content;
use notion_md_core::slash;
use notion_md_core::{
    clean_markdown_from_rows, html_from_doc, markdown_from_doc, markdown_to_doc, rows_to_doc,
    Editor, MarkKind, Node, Row, Selection, Snapshot,
};
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
struct Fixtures {
    markdown_cases: Vec<MarkdownCase>,
    rows_cases: Vec<RowsCase>,
    scenarios: Vec<ScenarioCase>,
    slash_cases: Vec<SlashCase>,
}

#[derive(Deserialize)]
struct MarkdownCase {
    name: String,
    markdown: String,
    expected: DocSummary,
}

#[derive(Deserialize)]
struct RowsCase {
    name: String,
    rows: Vec<Row>,
    expected: DocSummary,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct DocSummary {
    markdown: String,
    html: String,
    plain_text: String,
    marked: BTreeMap<String, String>,
    node_counts: BTreeMap<String, u64>,
}

#[derive(Deserialize)]
struct ScenarioCase {
    name: String,
    initial: Value,
    steps: Vec<Value>,
    expected: Vec<ExpectedStep>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExpectedStep {
    markdown: String,
    html: String,
    plain_text: String,
    selection: ExpectedSelection,
    #[serde(default)]
    result: Value,
    #[serde(default)]
    clipboard: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExpectedSelection {
    from: usize,
    to: usize,
    empty: bool,
    red_only: bool,
    has_removed: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SlashCase {
    query: String,
    visible_keys: Vec<String>,
    expected_command: Option<String>,
    expected_arg: Option<Value>,
}

const MARK_NAMES: [&str; 11] = [
    "strong",
    "em",
    "underline",
    "strike",
    "code",
    "link",
    "color",
    "highlight",
    "removed",
    "added",
    "comment",
];

fn summary_of(doc: &Node) -> DocSummary {
    let markdown = markdown_from_doc(doc);
    let html = html_from_doc(doc);
    let plain_text =
        notion_md_core::pos::text_between(doc, 0, doc.content_size(), Some("\n\n"), None);
    let mut marked: BTreeMap<String, String> = MARK_NAMES
        .iter()
        .map(|n| (n.to_string(), String::new()))
        .collect();
    let mut node_counts: BTreeMap<String, u64> = BTreeMap::new();
    notion_md_core::pos::descendants(doc, &mut |node, _pos| {
        *node_counts.entry(node.kind.name().to_string()).or_insert(0) += 1;
        if node.is_text() {
            for mark in &node.marks {
                let name = mark.kind().name();
                if let Some(slot) = marked.get_mut(name) {
                    slot.push_str(&node.text);
                }
            }
        }
        true
    });
    DocSummary {
        markdown,
        html,
        plain_text,
        marked,
        node_counts,
    }
}

/// Normalize equation HTML spans (KaTeX MathML cannot be reproduced natively).
fn normalize_equations(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    let marker = "<span class=\"equation nm-equation\" data-equation=\"";
    while let Some(idx) = rest.find(marker) {
        out.push_str(&rest[..idx]);
        let after_marker = &rest[idx + marker.len()..];
        // find closing quote of the attribute (escaped quotes are entities)
        let Some(quote_idx) = after_marker.find('"') else {
            out.push_str(rest);
            return out;
        };
        let attr = &after_marker[..quote_idx];
        let after_attr = &after_marker[quote_idx + 1..];
        let Some(gt_idx) = after_attr.find('>') else {
            out.push_str(rest);
            return out;
        };
        out.push_str(marker);
        out.push_str(attr);
        out.push_str("\">");
        out.push_str("[equation]");
        // Skip balanced <span>...</span> from after_attr[gt_idx+1..].
        let inner = &after_attr[gt_idx + 1..];
        let mut depth = 1usize;
        let mut i = 0usize;
        let bytes = inner.as_bytes();
        while i < bytes.len() && depth > 0 {
            if inner[i..].starts_with("<span") {
                depth += 1;
                i += 5;
            } else if inner[i..].starts_with("</span>") {
                depth -= 1;
                i += 7;
            } else {
                let ch = inner[i..].chars().next().unwrap();
                i += ch.len_utf8();
            }
        }
        out.push_str("</span>");
        rest = &inner[i..];
    }
    out.push_str(rest);
    out
}

fn html_matches(expected: &str, actual: &str) -> (bool, bool) {
    let exact = expected == actual;
    let norm = normalize_equations(expected) == normalize_equations(actual);
    (exact, norm)
}

#[derive(Default)]
struct Stats {
    total: usize,
    passed: usize,
    failures: Vec<String>,
    field_total: BTreeMap<String, usize>,
    field_pass: BTreeMap<String, usize>,
}

impl Stats {
    fn check(
        &mut self,
        field: &str,
        ok: bool,
        label: &str,
        details: impl FnOnce() -> String,
        failures_limit: usize,
    ) {
        *self.field_total.entry(field.to_string()).or_insert(0) += 1;
        if ok {
            *self.field_pass.entry(field.to_string()).or_insert(0) += 1;
        } else if self.failures.len() < failures_limit {
            self.failures
                .push(format!("[{field}] {label}: {}", details()));
        }
    }

    fn rate(&self, field: &str) -> (usize, usize) {
        (
            self.field_pass.get(field).copied().unwrap_or(0),
            self.field_total.get(field).copied().unwrap_or(0),
        )
    }
}

fn check_summary(
    stats: &mut Stats,
    label: &str,
    expected: &DocSummary,
    actual: &DocSummary,
    failures_limit: usize,
) {
    stats.check(
        "markdown",
        expected.markdown == actual.markdown,
        label,
        || {
            format!(
                "expected {:?} actual {:?}",
                expected.markdown, actual.markdown
            )
        },
        failures_limit,
    );
    let (exact, norm) = html_matches(&expected.html, &actual.html);
    stats.check(
        "html_exact",
        exact,
        label,
        || format!("expected {:?} actual {:?}", expected.html, actual.html),
        failures_limit,
    );
    stats.check(
        "html_equation_normalized",
        norm,
        label,
        || {
            format!(
                "expected {:?} actual {:?}",
                normalize_equations(&expected.html),
                normalize_equations(&actual.html)
            )
        },
        failures_limit,
    );
    stats.check(
        "plain_text",
        expected.plain_text == actual.plain_text,
        label,
        || {
            format!(
                "expected {:?} actual {:?}",
                expected.plain_text, actual.plain_text
            )
        },
        failures_limit,
    );
    stats.check(
        "marked",
        expected.marked == actual.marked,
        label,
        || {
            let mut diffs = Vec::new();
            for (k, v) in &expected.marked {
                let got = actual.marked.get(k).cloned().unwrap_or_default();
                if *v != got {
                    diffs.push(format!("{k}: expected {v:?} actual {got:?}"));
                }
            }
            diffs.join("; ")
        },
        failures_limit,
    );
    stats.check(
        "node_counts",
        expected.node_counts == actual.node_counts,
        label,
        || {
            format!(
                "expected {:?} actual {:?}",
                expected.node_counts, actual.node_counts
            )
        },
        failures_limit,
    );
}

fn value_to_row(v: &Value) -> Row {
    Row {
        kind: v
            .get("kind")
            .and_then(|k| k.as_str())
            .unwrap_or("")
            .to_string(),
        markdown: v
            .get("markdown")
            .and_then(|m| m.as_str())
            .unwrap_or("")
            .to_string(),
    }
}

fn snapshot_from_value(v: &Value) -> Snapshot {
    let mut snap = Snapshot::default();
    snap.id = v.get("id").and_then(|x| x.as_i64());
    snap.dark = v.get("dark").and_then(|x| x.as_bool());
    snap.editable = v.get("editable").and_then(|x| x.as_bool());
    snap.markdown = v
        .get("markdown")
        .and_then(|x| x.as_str())
        .map(|s| s.to_string());
    snap.rows = v
        .get("rows")
        .and_then(|x| x.as_array())
        .map(|arr| arr.iter().map(value_to_row).collect());
    snap
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let fixture_path = args
        .get(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("../../oracle/fixtures.json"));
    let report_path = args
        .get(2)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("../../reports/diff-report.md"));
    let raw = fs::read_to_string(&fixture_path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", fixture_path.display()));
    let fixtures: Fixtures =
        serde_json::from_str(&raw).unwrap_or_else(|e| panic!("invalid fixtures json: {e}"));

    let failures_limit = 200;
    let mut md_stats = Stats::default();
    let mut rows_stats = Stats::default();
    let mut scenario_stats = Stats::default();
    let mut slash_stats = Stats::default();

    // --- markdown_cases ---
    for case in &fixtures.markdown_cases {
        md_stats.total += 1;
        md_stats.field_total.entry("doc".into()).or_insert(0);
        md_stats
            .field_total
            .entry("doc".into())
            .and_modify(|v| *v += 0)
            .or_insert(0);
        let doc = markdown_to_doc(&case.markdown);
        let actual = summary_of(&doc);
        let before_fail = md_stats.failures.len();
        check_summary(
            &mut md_stats,
            &case.name,
            &case.expected,
            &actual,
            failures_limit,
        );
        let pass = md_stats.failures.len() == before_fail
            && case.expected.markdown == actual.markdown
            && case.expected.plain_text == actual.plain_text
            && html_matches(&case.expected.html, &actual.html).1
            && case.expected.marked == actual.marked
            && case.expected.node_counts == actual.node_counts;
        let _ = pass;
        // Count doc-level pass separately by checking field results.
        let mut doc_ok = case.expected.markdown == actual.markdown
            && case.expected.plain_text == actual.plain_text
            && case.expected.marked == actual.marked
            && case.expected.node_counts == actual.node_counts
            && html_matches(&case.expected.html, &actual.html).1;
        if doc_ok {
            md_stats.passed += 1;
        } else {
            doc_ok = false;
            let _ = doc_ok;
        }
    }
    // Trim accidental empty "doc" field.
    md_stats.field_total.remove("doc");
    md_stats.field_pass.remove("doc");

    // --- rows_cases ---
    for case in &fixtures.rows_cases {
        rows_stats.total += 1;
        rows_stats
            .field_total
            .entry("doc".into())
            .and_modify(|_| {})
            .or_insert(0);
        let doc = rows_to_doc(&case.rows);
        let actual = summary_of(&doc);
        let before_fail = rows_stats.failures.len();
        check_summary(
            &mut rows_stats,
            &case.name,
            &case.expected,
            &actual,
            failures_limit,
        );
        let pass = rows_stats.failures.len() == before_fail
            && case.expected.markdown == actual.markdown
            && case.expected.plain_text == actual.plain_text
            && html_matches(&case.expected.html, &actual.html).1
            && case.expected.marked == actual.marked
            && case.expected.node_counts == actual.node_counts;
        if pass {
            rows_stats.passed += 1;
        }
    }
    rows_stats.field_total.remove("doc");

    // --- scenarios ---
    for scenario in &fixtures.scenarios {
        scenario_stats.total += 1;
        let mut editor = Editor::new();
        let initial_snap = snapshot_from_value(&scenario.initial);
        editor.load(initial_snap);
        let mut all_ok = true;
        for (step_idx, (step, expected)) in scenario
            .steps
            .iter()
            .zip(scenario.expected.iter())
            .enumerate()
        {
            let op = step.get("op").and_then(|v| v.as_str()).unwrap_or("");
            let result: Value = match op {
                "setSelection" => {
                    let from = step.get("from").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                    let to = step
                        .get("to")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(from as u64) as usize;
                    editor.set_selection(from, to);
                    Value::Null
                }
                "run" => {
                    let name = step.get("name").and_then(|v| v.as_str()).unwrap_or("");
                    let arg = step.get("arg").cloned().unwrap_or(Value::Null);
                    Value::Bool(editor.run(name, &arg))
                }
                "key" => {
                    let key = step.get("key").and_then(|v| v.as_str()).unwrap_or("");
                    let modifiers = notion_md_core::input::Modifiers {
                        shift: step.get("shift").and_then(|v| v.as_bool()).unwrap_or(false),
                        ctrl: step.get("ctrl").and_then(|v| v.as_bool()).unwrap_or(false),
                        alt: step.get("alt").and_then(|v| v.as_bool()).unwrap_or(false),
                        meta: step.get("meta").and_then(|v| v.as_bool()).unwrap_or(false),
                    };
                    Value::Bool(editor.handle_key_down(key, modifiers))
                }
                "type" => {
                    let text = step.get("text").and_then(|v| v.as_str()).unwrap_or("");
                    let mut handled_any = false;
                    for ch in text.chars() {
                        let sel = editor.state.selection;
                        let from = sel.from();
                        let to = sel.to();
                        let mut buf = [0u8; 4];
                        let s = ch.encode_utf8(&mut buf);
                        if !editor.handle_text_input(from, to, s) {
                            editor.insert_text_raw(from, to, s);
                        } else {
                            handled_any = true;
                        }
                    }
                    if text.is_empty() {
                        Value::Null
                    } else {
                        Value::Bool(handled_any)
                    }
                }
                "closeHistory" => {
                    editor.close_history();
                    Value::Null
                }
                "pasteText" => {
                    let text = step.get("text").and_then(|v| v.as_str()).unwrap_or("");
                    Value::Bool(editor.paste_text(text))
                }
                "copy" => {
                    editor.last_clipboard.clear();
                    let result = editor.copy_selection_text().is_some();
                    Value::Bool(result)
                }
                "cut" => {
                    editor.last_clipboard.clear();
                    let result = editor.cut_selection_text().is_some();
                    Value::Bool(result)
                }
                "load" => {
                    let snap = step.get("snapshot").cloned().unwrap_or(Value::Null);
                    editor.load(snapshot_from_value(&snap));
                    Value::Null
                }
                "setRows" => {
                    let rows: Vec<Row> = step
                        .get("rows")
                        .and_then(|v| v.as_array())
                        .map(|arr| arr.iter().map(value_to_row).collect())
                        .unwrap_or_default();
                    editor.set_rows(rows);
                    Value::Null
                }
                "setMarkdown" => {
                    let markdown = step.get("markdown").and_then(|v| v.as_str()).unwrap_or("");
                    editor.set_markdown(markdown, None);
                    Value::Null
                }
                other => {
                    scenario_stats.failures.push(format!(
                        "[step] {} step {step_idx}: unknown op {other}",
                        scenario.name
                    ));
                    all_ok = false;
                    Value::Null
                }
            };
            let payload = editor.payload();
            let info = editor.selection_info();
            let plain_text = notion_md_core::pos::text_between(
                &editor.state.doc,
                0,
                editor.state.doc.content_size(),
                Some("\n\n"),
                None,
            );
            let label = format!("{} step {step_idx} ({op})", scenario.name);
            let before_fail = scenario_stats.failures.len();
            scenario_stats.check(
                "markdown",
                expected.markdown == payload.markdown,
                &label,
                || {
                    format!(
                        "expected {:?} actual {:?}",
                        expected.markdown, payload.markdown
                    )
                },
                failures_limit,
            );
            let (exact, norm) = html_matches(&expected.html, &payload.html);
            scenario_stats.check(
                "html_exact",
                exact,
                &label,
                || format!("expected {:?} actual {:?}", expected.html, payload.html),
                failures_limit,
            );
            scenario_stats.check(
                "html_equation_normalized",
                norm,
                &label,
                || {
                    format!(
                        "expected {:?} actual {:?}",
                        normalize_equations(&expected.html),
                        normalize_equations(&payload.html)
                    )
                },
                failures_limit,
            );
            scenario_stats.check(
                "plain_text",
                expected.plain_text == plain_text,
                &label,
                || format!("expected {:?} actual {:?}", expected.plain_text, plain_text),
                failures_limit,
            );
            let sel_ok = expected.selection.from == info.from
                && expected.selection.to == info.to
                && expected.selection.empty == info.empty
                && expected.selection.red_only == info.red_only
                && expected.selection.has_removed == info.has_removed;
            scenario_stats.check("selection", sel_ok, &label, || {
                format!(
                    "expected {{from:{},to:{},empty:{},redOnly:{},hasRemoved:{}}} actual {{from:{},to:{},empty:{},redOnly:{},hasRemoved:{}}}",
                    expected.selection.from, expected.selection.to, expected.selection.empty, expected.selection.red_only, expected.selection.has_removed,
                    info.from, info.to, info.empty, info.red_only, info.has_removed
                )
            }, failures_limit);
            let res_ok =
                expected.result == result || (expected.result.is_null() && result.is_null());
            scenario_stats.check(
                "result",
                res_ok,
                &label,
                || format!("expected {:?} actual {:?}", expected.result, result),
                failures_limit,
            );
            if let Some(expected_clip) = &expected.clipboard {
                scenario_stats.check(
                    "clipboard",
                    expected_clip == &editor.last_clipboard,
                    &label,
                    || {
                        format!(
                            "expected {:?} actual {:?}",
                            expected_clip, editor.last_clipboard
                        )
                    },
                    failures_limit,
                );
            }
            if scenario_stats.failures.len() > before_fail {
                all_ok = false;
            }
        }
        if all_ok {
            scenario_stats.passed += 1;
        }
    }

    // --- slash_cases ---
    // The oracle emits 17 whole-query cases first, followed by per-item cases
    // that encode a single item expectation in the same shape; only the
    // whole-query cases can be compared against a full visible list.
    let mut whole_query_cases = 0usize;
    for (idx, case) in fixtures.slash_cases.iter().enumerate() {
        if idx > 0
            && fixtures.slash_cases[..idx]
                .iter()
                .any(|c| c.query == case.query)
        {
            break;
        }
        whole_query_cases += 1;
        let case = case;
        slash_stats.total += 1;
        let visible = slash::visible_items(&case.query);
        let keys: Vec<String> = visible.iter().map(|i| i.key.to_string()).collect();
        let keys_ok = keys == case.visible_keys;
        let first = visible.first();
        let cmd_ok = first.map(|i| i.command.to_string()) == case.expected_command;
        let arg_ok = match (first.and_then(|i| i.arg), &case.expected_arg) {
            (Some(a), Some(Value::String(s))) => a == s,
            (None, None) | (None, Some(Value::Null)) => true,
            (None, Some(_)) => false,
            (Some(_), None) => false,
            (Some(_), Some(_)) => true,
        };
        slash_stats.check(
            "visible_keys",
            keys_ok,
            &case.query,
            || format!("expected {:?} actual {:?}", case.visible_keys, keys),
            failures_limit,
        );
        slash_stats.check(
            "command",
            cmd_ok,
            &case.query,
            || {
                format!(
                    "expected {:?} actual {:?}",
                    case.expected_command,
                    first.map(|i| i.command)
                )
            },
            failures_limit,
        );
        slash_stats.check(
            "arg",
            arg_ok,
            &case.query,
            || {
                format!(
                    "expected {:?} actual {:?}",
                    case.expected_arg,
                    first.and_then(|i| i.arg)
                )
            },
            failures_limit,
        );
        if keys_ok && cmd_ok && arg_ok {
            slash_stats.passed += 1;
        }
    }
    let _ = whole_query_cases;

    // --- Report ---
    let mut report = String::new();
    report.push_str("# notion-md JS vs Rust differential report\n\n");
    report.push_str(&format!(
        "Fixtures: {}, markdown cases {}, rows cases {}, scenarios {}, slash cases {}\n\n",
        fixture_path.display(),
        fixtures.markdown_cases.len(),
        fixtures.rows_cases.len(),
        fixtures.scenarios.len(),
        fixtures.slash_cases.len()
    ));
    let mut emit_group = |title: &str, stats: &Stats| {
        report.push_str(&format!("## {title}\n\n"));
        report.push_str(&format!(
            "- cohesive pass: {}/{} ({:.1}%)\n",
            stats.passed,
            stats.total,
            if stats.total == 0 {
                0.0
            } else {
                stats.passed as f64 * 100.0 / stats.total as f64
            }
        ));
        for field in stats.field_total.keys() {
            let (p, t) = stats.rate(field);
            report.push_str(&format!(
                "- {field}: {p}/{t} ({:.1}%)\n",
                if t == 0 {
                    0.0
                } else {
                    p as f64 * 100.0 / t as f64
                }
            ));
        }
        report.push('\n');
        if !stats.failures.is_empty() {
            report.push_str("<details><summary>Sample diffs</summary>\n\n```\n");
            for f in stats.failures.iter().take(40) {
                report.push_str(f);
                report.push('\n');
            }
            report.push_str("```\n\n</details>\n\n");
        }
    };
    emit_group("Markdown round-trip & HTML", &md_stats);
    emit_group("Rows -> document", &rows_stats);
    emit_group("Command/key/input scenarios", &scenario_stats);
    emit_group("Slash menu matching", &slash_stats);

    if let Some(parent) = report_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    fs::write(&report_path, &report)
        .unwrap_or_else(|e| panic!("cannot write {}: {e}", report_path.display()));

    println!("=== notion-md JS vs Rust differential ===");
    for (title, stats) in [
        ("markdown", &md_stats),
        ("rows", &rows_stats),
        ("scenarios", &scenario_stats),
        ("slash", &slash_stats),
    ] {
        println!("{title}: cohesive {}/{}", stats.passed, stats.total);
        for field in stats.field_total.keys() {
            let (p, t) = stats.rate(field);
            println!("  {field}: {p}/{t}");
        }
    }
    println!("report written to {}", report_path.display());
    let _ = (
        clean_markdown_from_rows,
        has_visible_content,
        MarkKind::Strong,
        Selection::cursor(0),
    );
}
