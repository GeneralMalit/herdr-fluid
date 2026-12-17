//! Equation rendering.
//!
//! The JavaScript implementation renders LaTeX to MathML with KaTeX. There is
//! no Rust KaTeX port, so the native implementation keeps the LaTeX source and
//! renders a readable, escaped fallback. This is the one intentional HTML
//! divergence and is reported by the differential harness.

use crate::sanitize::escape_html;

pub const MAX_LATEX: usize = 2000;

pub fn clamp_latex(latex: &str) -> String {
    // JS String.prototype.slice(0, 2000) slices UTF-16 code units.
    let units: usize = latex.encode_utf16().count();
    if units <= MAX_LATEX {
        return latex.to_string();
    }
    let mut out = String::new();
    let mut count = 0usize;
    for ch in latex.chars() {
        let len = ch.len_utf16();
        if count + len > MAX_LATEX {
            break;
        }
        out.push(ch);
        count += len;
    }
    out
}

/// HTML placed inside an equation span (mirrors `renderEquationHTML`).
pub fn render_equation_html(latex: &str) -> String {
    let source = clamp_latex(latex);
    let escaped = escape_html(&source);
    format!(
        "<span class=\"katex-fallback\" data-latex=\"{}\">{}</span><math><mtext>{}</mtext></math>",
        escaped, escaped, escaped
    )
}
