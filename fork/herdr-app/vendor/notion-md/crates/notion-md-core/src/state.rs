//! Selection, document state, payload and selection info types.

use serde::{Deserialize, Serialize};

use crate::model::{Mark, Node};
use crate::pos::selection_near;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Selection {
    pub anchor: usize,
    pub head: usize,
}

impl Selection {
    pub fn new(anchor: usize, head: usize) -> Selection {
        Selection { anchor, head }
    }

    pub fn from_to(from: usize, to: usize) -> Selection {
        Selection {
            anchor: from,
            head: to,
        }
    }

    pub fn cursor(pos: usize) -> Selection {
        Selection {
            anchor: pos,
            head: pos,
        }
    }

    pub fn from(&self) -> usize {
        self.anchor.min(self.head)
    }

    pub fn to(&self) -> usize {
        self.anchor.max(self.head)
    }

    pub fn empty(&self) -> bool {
        self.anchor == self.head
    }

    pub fn eq(&self, other: &Selection) -> bool {
        self.anchor == other.anchor && self.head == other.head
    }

    /// Mirrors `TextSelection.create(doc, from, to)`.
    pub fn create(doc: &Node, from: usize, to: usize) -> Selection {
        let max = doc.content_size();
        Selection {
            anchor: from.min(max),
            head: to.min(max),
        }
    }

    /// Mirrors `Selection.near(doc.resolve(pos), bias)` for text selections.
    pub fn near(doc: &Node, pos: usize, bias: isize) -> Selection {
        let p = selection_near(doc, pos, bias);
        Selection::cursor(p)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DocState {
    pub doc: Node,
    pub selection: Selection,
    pub stored_marks: Option<Vec<Mark>>,
}

impl DocState {
    pub fn new(doc: Node, selection: Selection) -> DocState {
        DocState {
            doc,
            selection,
            stored_marks: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StoredSelection {
    pub anchor: usize,
    pub head: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EditorStateJson {
    #[serde(default = "default_version")]
    pub version: u32,
    pub doc: Node,
    pub selection: StoredSelection,
    #[serde(default)]
    pub stored_marks: Option<Vec<Mark>>,
    pub markdown: String,
    pub html: String,
}

fn default_version() -> u32 {
    1
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Payload {
    #[serde(default)]
    pub id: Option<i64>,
    pub markdown: String,
    pub html: String,
    pub state: EditorStateJson,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectionInfo {
    pub empty: bool,
    pub from: usize,
    pub to: usize,
    pub rect: Option<Rect>,
    pub red_only: bool,
    pub has_removed: bool,
    pub is_active: bool,
}

impl SelectionInfo {
    pub fn default_info() -> SelectionInfo {
        SelectionInfo {
            empty: true,
            from: 0,
            to: 0,
            rect: None,
            red_only: false,
            has_removed: false,
            is_active: false,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RowInput {
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub markdown: String,
}

/// Snapshot passed to `Editor::load`.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub id: Option<i64>,
    pub markdown: Option<String>,
    pub rows: Option<Vec<crate::rows::Row>>,
    pub state: Option<EditorStateJson>,
    pub dark: Option<bool>,
    pub editable: Option<bool>,
}
