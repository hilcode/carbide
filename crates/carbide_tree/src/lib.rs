//! Trees stored flat, in post-order, so that nothing that holds, copies, compares, or builds one recurses once per
//! level: dropping, cloning, comparing, and printing a tree are loops over a vector, however deeply the tree nests.
//!
//! A node comes after its children, so the children of a node are found by walking back from it: the last child is
//! the node just before it, and each earlier child is the node just before the subtree of the child after it. Each
//! node stores its child count and the size of its subtree, which is all that this walk needs.
//!
//! A `TreeBuilder` is the only way to make a `Tree` or a `Forest`. It checks the order of the nodes it is given and
//! how many there are, so every tree is well-formed and within its `NodeLimit`.

mod builder;
mod error;
mod forest;
mod node;
mod table;
mod tree;

pub use builder::TreeBuilder;
pub use error::TreeError;
pub use forest::Forest;
pub use node::TreeNode;
pub use table::{ChildCount, NodeLimit, NodePosition};
pub use tree::Tree;
