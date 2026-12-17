//! Preset pane arrangements for a tab (herdr-fluid): rebuilds the tab's tree from its panes.
use crate::layout::{Axis, Node, Size};

/// A preset shape for a tab's panes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Tiled,
    Columns,
    Rows,
    Master,
}

impl Mode {
    /// "tiled" | "columns" | "rows" | "master" -> Some(mode); anything else None.
    pub fn parse(name: &str) -> Option<Mode> {
        Some(match name {
            "tiled" => Mode::Tiled,
            "columns" => Mode::Columns,
            "rows" => Mode::Rows,
            "master" => Mode::Master,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Mode::Tiled => "tiled",
            Mode::Columns => "columns",
            Mode::Rows => "rows",
            Mode::Master => "master",
        }
    }
}

/// Every pane and inner container takes an equal share of its parent.
const EVEN: Size = Size::Weight { weight: 1.0 };

/// A container that takes an even share of its parent.
fn even_container(id: String, axis: Axis, children: Vec<Node>) -> Node {
    let mut node = Node::container(id, axis, children);
    node.size = Some(EVEN);
    node
}

/// Rebuilds `root` so its panes (in `root.panes()` order) take the shape of `mode` with even sizes.
pub fn arrange(root: &Node, mode: Mode, focused: Option<&str>, fresh: &mut impl FnMut() -> String) -> Node {
    let mut panes: Vec<Node> = root
        .panes()
        .into_iter()
        .map(|pane| {
            let mut pane = pane.clone();
            pane.size = Some(EVEN);
            pane
        })
        .collect();
    match panes.len() {
        0 => return root.clone(),
        1 => {
            let mut only = panes.remove(0);
            only.size = None;
            return only;
        }
        _ => {}
    }
    let n = panes.len();
    let outer_id = if root.axis().is_some() { root.id.clone() } else { fresh() };
    let mut out = match mode {
        Mode::Columns => even_container(outer_id, Axis::Row, panes),
        Mode::Rows => even_container(outer_id, Axis::Column, panes),
        Mode::Tiled => {
            let cols = (n as f64).sqrt().ceil() as usize;
            let rows = n.div_ceil(cols);
            let mut rest = panes.into_iter();
            let mut groups: Vec<Vec<Node>> =
                (0..rows).map(|_| rest.by_ref().take(cols).collect::<Vec<Node>>()).collect();
            if rows == 1 {
                even_container(outer_id, Axis::Row, groups.remove(0))
            } else {
                let lines: Vec<Node> = groups
                    .into_iter()
                    .map(|mut group| {
                        if group.len() == 1 {
                            group.remove(0)
                        } else {
                            even_container(fresh(), Axis::Row, group)
                        }
                    })
                    .collect();
                even_container(outer_id, Axis::Column, lines)
            }
        }
        Mode::Master => {
            if let Some(i) = focused.and_then(|f| panes.iter().position(|p| p.id == f)) {
                let master = panes.remove(i);
                panes.insert(0, master);
            }
            if n == 2 {
                even_container(outer_id, Axis::Row, panes)
            } else {
                let stack = panes.split_off(1);
                panes.push(even_container(fresh(), Axis::Column, stack));
                even_container(outer_id, Axis::Row, panes)
            }
        }
    };
    out.size = root.size;
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Content;

    const NAMES: [&str; 7] = ["a", "b", "c", "d", "e", "f", "g"];

    fn pane(id: &str) -> Node {
        Node::block(id, Content::Terminal { terminal: format!("t-{id}") })
    }

    fn root_of(n: usize) -> Node {
        Node::container("root", Axis::Row, (0..n).map(|i| pane(NAMES[i])).collect())
    }

    fn counter() -> impl FnMut() -> String {
        let mut i = 0;
        move || {
            i += 1;
            format!("n{i}")
        }
    }

    fn shape(node: &Node) -> String {
        match node.axis() {
            None => node.id.clone(),
            Some(axis) => {
                let open = if axis == Axis::Row { "row" } else { "col" };
                let kids: Vec<String> = node.children().iter().map(shape).collect();
                format!("{open}[{}]", kids.join(","))
            }
        }
    }

    fn ids(node: &Node) -> Vec<String> {
        node.panes().into_iter().map(|p| p.id.clone()).collect()
    }

    #[test]
    fn names_round_trip() {
        for mode in [Mode::Tiled, Mode::Columns, Mode::Rows, Mode::Master] {
            assert_eq!(Mode::parse(mode.name()), Some(mode));
        }
        assert_eq!(Mode::parse("spiral"), None);
    }

    #[test]
    fn empty_root_is_returned_unchanged() {
        let root = Node::container("root", Axis::Column, Vec::new());
        let mut fresh = counter();
        assert_eq!(arrange(&root, Mode::Tiled, None, &mut fresh), root);
    }

    #[test]
    fn single_pane_drops_its_size() {
        let root = root_of(1);
        let mut fresh = counter();
        let out = arrange(&root, Mode::Columns, None, &mut fresh);
        assert_eq!(out.id, "a");
        assert_eq!(out.size, None);
        assert_eq!(fresh(), "n1", "no id was drawn for a lone pane");
    }

    #[test]
    fn columns_and_rows_use_one_container() {
        let mut fresh = counter();
        let columns = arrange(&root_of(3), Mode::Columns, None, &mut fresh);
        assert_eq!(columns.axis(), Some(Axis::Row));
        assert_eq!(shape(&columns), "row[a,b,c]");
        let rows = arrange(&root_of(3), Mode::Rows, None, &mut fresh);
        assert_eq!(rows.axis(), Some(Axis::Column));
        assert_eq!(shape(&rows), "col[a,b,c]");
    }

    #[test]
    fn tiled_groups_panes_into_a_grid() {
        let cases = [
            (2, "row[a,b]"),
            (3, "col[row[a,b],c]"),
            (4, "col[row[a,b],row[c,d]]"),
            (5, "col[row[a,b,c],row[d,e]]"),
        ];
        for (n, expect) in cases {
            let mut fresh = counter();
            let out = arrange(&root_of(n), Mode::Tiled, None, &mut fresh);
            assert_eq!(shape(&out), expect, "{n} panes");
        }
    }

    #[test]
    fn reading_order_survives_every_mode() {
        let modes = [Mode::Tiled, Mode::Columns, Mode::Rows, Mode::Master];
        for n in 1..=7 {
            let root = root_of(n);
            for mode in modes {
                let mut fresh = counter();
                let out = arrange(&root, mode, None, &mut fresh);
                let want: Vec<String> = NAMES[..n].iter().map(|s| s.to_string()).collect();
                assert_eq!(ids(&out), want, "{n} panes in {mode:?}");
            }
        }
    }

    #[test]
    fn every_pane_and_inner_container_weighs_one() {
        let even = Some(Size::Weight { weight: 1.0 });
        for mode in [Mode::Tiled, Mode::Columns, Mode::Rows, Mode::Master] {
            let mut fresh = counter();
            let out = arrange(&root_of(5), mode, None, &mut fresh);
            for pane in out.panes() {
                assert_eq!(pane.size, even, "pane in {mode:?}");
            }
            for node in out.walk().into_iter().skip(1) {
                if node.axis().is_some() {
                    assert_eq!(node.size, even, "container in {mode:?}");
                }
            }
        }
    }

    #[test]
    fn panes_keep_their_content_and_title() {
        let mut titled = pane("a");
        titled.title = Some("main shell".to_string());
        let root = Node::container("root", Axis::Row, vec![titled, pane("b"), pane("c")]);
        let mut fresh = counter();
        let out = arrange(&root, Mode::Master, None, &mut fresh);
        let master = &out.children()[0];
        assert_eq!(master.id, "a");
        assert_eq!(master.title.as_deref(), Some("main shell"));
        assert_eq!(master.terminal(), Some("t-a"));
        assert_eq!(out.children()[1].children()[0].terminal(), Some("t-b"));
    }

    #[test]
    fn outer_keeps_the_roots_id_and_size() {
        let mut root = root_of(3);
        root.size = Some(Size::Px { px: 120.0 });
        let mut fresh = counter();
        let out = arrange(&root, Mode::Tiled, None, &mut fresh);
        assert_eq!(out.id, "root");
        assert_eq!(out.size, Some(Size::Px { px: 120.0 }));
        assert_eq!(out.children()[0].id, "n1", "inner group takes a fresh id");
        assert_eq!(out.children()[0].size, Some(Size::Weight { weight: 1.0 }));
    }

    #[test]
    fn master_puts_the_focused_pane_first() {
        let mut fresh = counter();
        let out = arrange(&root_of(3), Mode::Master, Some("b"), &mut fresh);
        assert_eq!(shape(&out), "row[b,col[a,c]]");
    }

    #[test]
    fn master_with_unknown_focus_keeps_order() {
        for focused in [None, Some("zzz")] {
            let mut fresh = counter();
            let out = arrange(&root_of(3), Mode::Master, focused, &mut fresh);
            assert_eq!(shape(&out), "row[a,col[b,c]]");
        }
    }

    #[test]
    fn master_two_panes_sit_beside_each_other() {
        let mut fresh = counter();
        let out = arrange(&root_of(2), Mode::Master, Some("b"), &mut fresh);
        assert_eq!(shape(&out), "row[b,a]");
        let flat = arrange(&root_of(2), Mode::Master, None, &mut fresh);
        assert_eq!(shape(&flat), "row[a,b]");
    }

    #[test]
    fn master_inner_column_takes_a_fresh_even_slot() {
        let mut fresh = counter();
        let out = arrange(&root_of(4), Mode::Master, None, &mut fresh);
        assert_eq!(out.id, "root");
        let stack = &out.children()[1];
        assert_eq!(stack.id, "n1");
        assert_eq!(stack.axis(), Some(Axis::Column));
        assert_eq!(stack.size, Some(Size::Weight { weight: 1.0 }));
        assert_eq!(shape(stack), "col[b,c,d]");
    }
}
