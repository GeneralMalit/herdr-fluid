//! notion-md core: a native port of the Markdown editor's document model,
//! codec, commands and editor runtime.
//!
//! Positions use UTF-16 code units like ProseMirror; Markdown remains the
//! canonical stored value.

pub mod commands;
pub mod editor;
pub mod html;
pub mod input;
pub mod markdown;
pub mod math;
pub mod model;
pub mod parse;
pub mod pos;
pub mod rows;
pub mod sanitize;
pub mod slash;
pub mod state;
pub mod tree;

pub use commands::run_command;
pub use editor::{equation_text, red_free_slice_text, DocChange, Editor};
pub use html::{html_from_doc, render_markdown};
pub use markdown::markdown_from_doc;
pub use model::{Align, Mark, MarkKind, Node, NodeKind, RowKind};
pub use parse::markdown_to_doc;
pub use pos::{resolve, selection_near};
pub use rows::{clean_markdown_from_rows, rows_to_doc, Row};
pub use state::{
    DocState, EditorStateJson, Payload, Rect, Selection, SelectionInfo, Snapshot, StoredSelection,
};
