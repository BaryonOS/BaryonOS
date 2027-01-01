//! TEST only: the tree of a small window, made as large as that of the fullest one, so that
//! `tools/run_table_editor.py --measure` needs no screen of 1920 by 1080 and no large file.
use ui_core::semantics::{Node, Role};

/// What the test `the_largest_table_fits_with_the_header_and_the_cursor` makes at most.
pub const NODES: usize = 499;
pub const BYTES: usize = 37_969;
/// An encoded node with a label and nothing else, without the bytes of the label.
const NODE: usize = 35;
const LABEL: &str = "0123456789abcdefghijklmnopqrstuvwxyz0123456789abcdefghijklmnopqrstuvwxyz";

/// Adds texts to the `count` nodes, which take `length` bytes, up to `NODES` and `BYTES`.
pub fn fill(nodes: &mut [Node<'_>], count: usize, length: usize) -> usize {
    let (root, more) = (nodes[0], NODES - count);
    let letters = BYTES - length - more * NODE;
    for (index, node) in nodes[count..NODES].iter_mut().enumerate() {
        *node = Node {
            // No window of Sheets uses these numbers.
            id: 0xff00_0000 + index as u32,
            parent: root.id,
            role: Role::Text,
            label: &LABEL[..letters / more + usize::from(index < letters % more)],
            bounds: root.bounds,
            ..Node::default()
        };
    }
    NODES
}
