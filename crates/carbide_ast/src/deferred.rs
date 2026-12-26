use carbide_tree::{ChildCount, NodeLimit, Tree, TreeBuilder, TreeError};

/// A `TreeBuilder` that reports the first node that could not be added only when it is finished.
#[derive(Debug)]
pub(crate) struct DeferredTreeBuilder<Node>(
    /// The nodes so far, or why the first one that could not be added was refused.
    Result<TreeBuilder<Node>, TreeError>,
);

impl<Node> DeferredTreeBuilder<Node> {
    pub(crate) fn new(limit: NodeLimit) -> Self {
        Self(Ok(TreeBuilder::new(limit)))
    }

    /// Adds a node, unless an earlier one was refused.
    pub(crate) fn push(&mut self, node: Node, child_count: ChildCount) {
        if let Ok(tree_builder) = &mut self.0 {
            if let Err(error) = tree_builder.push(node, child_count) {
                self.0 = Err(error);
            }
        }
    }

    pub(crate) fn finish(self) -> Result<Tree<Node>, TreeError> {
        self.0?.finish_tree()
    }
}
