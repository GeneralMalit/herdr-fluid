//! One-dependency façade for `notion-md`.
//!
//! By default this re-exports the entire renderer-agnostic core, so a host
//! with its own renderer can depend on `notion-md` alone:
//!
//! ```toml
//! [dependencies]
//! notion-md = { path = "../notion-md/crates/notion-md" }
//! ```
//!
//! A GPUI host adds `features = ["gpui"]`; the GPUI surface is then available
//! both under `notion_md::gpui::*` and directly at the crate root:
//!
//! ```toml
//! [dependencies]
//! notion-md = { path = "../notion-md/crates/notion-md", features = ["gpui"] }
//! ```

// Renderer-agnostic core: document model, codec, commands, history, state.
pub use notion_md_core::*;

/// GPUI frontend (`EditorView`, `Viewer`, theme and key-binding setup).
///
/// Only available with the `gpui` feature. The most commonly used items are
/// also re-exported at the crate root for one-line embedding in a GPUI host.
#[cfg(feature = "gpui")]
pub mod gpui {
    pub use notion_md_gpui::*;
}

#[cfg(feature = "gpui")]
pub use notion_md_gpui::{init, EditorOptions, EditorView, Theme, ThemeMode, Viewer};
