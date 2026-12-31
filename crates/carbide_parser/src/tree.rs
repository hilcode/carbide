//! Syntax trees: the flat trees of `carbide_tree`, with a source span on every node.

use crate::error::ParseError;
use crate::error::ParseErrorKind;
use crate::form::Form;
use crate::form::FormList;
use crate::span::Spanned;
use carbide_tree::ChildCount;
use carbide_tree::Forest;
use carbide_tree::NodeLimit;
use carbide_tree::Tree;
use carbide_tree::TreeBuilder;
use carbide_tree::TreeError;
use carbide_tree::TreeNode;
use carbide_types::Span;

/// Any number of trees, one after the other.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SpannedForest<Kind>(Forest<Spanned<Kind>>);

impl<Kind> SpannedForest<Kind> {
    /// The root of each tree, in order.
    pub(crate) fn roots(&self) -> Vec<SpannedNode<'_, Kind>> {
        self.0.roots().into_iter().map(SpannedNode).collect()
    }
}

/// One tree, such as an expression or a pattern.
#[derive(Debug, Clone, PartialEq)]
pub struct SpannedTree<Kind>(Tree<Spanned<Kind>>);

impl<Kind> SpannedTree<Kind> {
    #[must_use]
    pub fn root(&self) -> SpannedNode<'_, Kind> {
        SpannedNode(self.0.root())
    }

    /// Every node, children before their parents.
    pub fn nodes(&self) -> impl ExactSizeIterator<Item = SpannedNode<'_, Kind>> {
        self.0.nodes().map(SpannedNode)
    }
}

/// A node of a tree, together with the tree it is in.
#[derive(Debug)]
pub struct SpannedNode<'tree, Kind>(TreeNode<'tree, Spanned<Kind>>);

impl<Kind> Clone for SpannedNode<'_, Kind> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<Kind> Copy for SpannedNode<'_, Kind> {}

impl<'tree, Kind> SpannedNode<'tree, Kind> {
    #[must_use]
    pub fn kind(self) -> &'tree Kind {
        self.0.item().item()
    }

    #[must_use]
    pub fn span(self) -> Span {
        self.0.item().span()
    }

    #[must_use]
    pub(crate) fn is_leaf(self) -> bool {
        self.0.is_leaf()
    }

    /// The most nodes that the forest or tree of this node may hold.
    #[must_use]
    pub fn limit(self) -> NodeLimit {
        self.0.limit()
    }

    /// The children in order.
    pub fn children(self) -> impl DoubleEndedIterator<Item = SpannedNode<'tree, Kind>> + ExactSizeIterator {
        self.0.children().map(SpannedNode)
    }
}

impl ParseError {
    /// The error for a node at `span` that could not be added to a forest.
    ///
    /// # Panics
    ///
    /// If `error` is anything but a lack of room, since only a node pushed before its children causes that.
    fn from_push_error(error: TreeError, span: Span) -> Self {
        assert_eq!(
            error,
            TreeError::TooManyNodes,
            "a node must have its children pushed before it"
        );
        ParseErrorKind::TooManyNodes.at(span)
    }
}

/// Builds a forest from nodes given in post-order: every node comes after its children.
#[derive(Debug)]
pub(crate) struct SpannedForestBuilder<Kind>(TreeBuilder<Spanned<Kind>>);

impl<Kind> SpannedForestBuilder<Kind> {
    pub(crate) fn new(limit: NodeLimit) -> Self {
        Self(TreeBuilder::new(limit))
    }

    /// Adds a node whose children are the last `child_count` nodes that have no parent yet. Fails, adding
    /// nothing, if the limit does not allow another node.
    ///
    /// # Panics
    ///
    /// If there are fewer than `child_count` nodes without a parent.
    pub(crate) fn push(&mut self, kind: Kind, span: Span, child_count: usize) -> Result<(), ParseError> {
        let child_count: ChildCount =
            ChildCount::try_from(child_count).map_err(|error: TreeError| ParseError::from_push_error(error, span))?;
        self.0
            .push(Spanned::new(kind, span), child_count)
            .map_err(|error: TreeError| ParseError::from_push_error(error, span))
    }

    pub(crate) fn finish_forest(self) -> SpannedForest<Kind> {
        SpannedForest(self.0.finish_forest())
    }

    /// Fails unless the pushed nodes form exactly one tree: every node but the last has a parent.
    pub(crate) fn finish_tree(self) -> Result<SpannedTree<Kind>, TreeError> {
        self.0.finish_tree().map(SpannedTree)
    }
}

/// What one form means as a node of a tree: the node, and the forms that become its children.
pub(crate) struct Expansion<'forms, Kind> {
    kind: Kind,
    span: Span,
    children: FormList<'forms>,
    /// Nodes that come after the node and its children, each having the one before it as its only child.
    wrappers: Vec<Spanned<Kind>>,
}

impl<'forms, Kind> Expansion<'forms, Kind> {
    /// Adds a parent above the outermost node so far, which becomes its only child.
    pub(crate) fn wrap(&mut self, wrapper: Spanned<Kind>) {
        self.wrappers.push(wrapper);
    }

    /// A node without children.
    pub(crate) fn leaf(kind: Kind, span: Span) -> Self {
        Self::new(kind, span, FormList::new())
    }

    pub(crate) const fn new(kind: Kind, span: Span, children: FormList<'forms>) -> Self {
        Self {
            kind,
            span,
            children,
            wrappers: Vec::new(),
        }
    }
}

/// Work that remains when building a tree.
enum Task<'forms, Kind> {
    /// Interpret a form, which leads to the nodes of its subtree.
    Expand(Form<'forms>),
    /// Add a node whose children have been added.
    Emit { node: Spanned<Kind>, child_count: usize },
}

impl<Kind> SpannedTree<Kind> {
    /// Builds the tree of `root` and everything below it, one form at a time. Every form is interpreted by `expand`,
    /// which looks at the form alone. The pending work is kept in a vector rather than in recursive calls, so a
    /// form may nest as deeply as memory allows. Building stops at the first error found, and forms are expanded
    /// outermost first, in source order. A form's own structure, such as the names of its bindings or its patterns,
    /// is checked when the form is expanded, so an error there is reported before one in any of its children, even
    /// if the child comes earlier in the source.
    pub(crate) fn build<'forms>(
        root: Form<'forms>,
        expand: impl Fn(Form<'forms>) -> Result<Expansion<'forms, Kind>, ParseError>,
    ) -> Result<Self, ParseError> {
        let mut builder: SpannedForestBuilder<Kind> = SpannedForestBuilder::new(root.limit());
        let mut pending: Vec<Task<'forms, Kind>> = vec![Task::Expand(root)];
        while let Some(task) = pending.pop() {
            match task {
                Task::Emit { node, child_count } => {
                    let span: Span = node.span();
                    builder.push(node.into_item(), span, child_count)?;
                }
                Task::Expand(form) => {
                    let expansion: Expansion<'forms, Kind> = expand(form)?;
                    for wrapper in expansion.wrappers.into_iter().rev() {
                        pending.push(Task::Emit {
                            node: wrapper,
                            child_count: 1,
                        });
                    }
                    pending.push(Task::Emit {
                        child_count: expansion.children.len(),
                        node: Spanned::new(expansion.kind, expansion.span),
                    });
                    pending.extend(expansion.children.into_iter().rev().map(Task::Expand));
                }
            }
        }
        Ok(builder
            .finish_tree()
            .expect("every node takes exactly the nodes pushed for its children"))
    }
}

#[cfg(test)]
mod tests {
    use super::SpannedForestBuilder;
    use super::SpannedNode;
    use super::SpannedTree;
    use crate::error::ParseError;
    use crate::error::ParseErrorKind;
    use carbide_tree::NodeLimit;
    use carbide_tree::TreeError;
    use carbide_types::Span;

    #[test]
    fn test_nodes_keep_their_kinds_and_spans() {
        let mut builder: SpannedForestBuilder<&str> = SpannedForestBuilder::new(NodeLimit::MAXIMUM);
        for (kind, column, child_count) in [("a", 1, 0), ("b", 3, 0), ("sum", 5, 2), ("c", 7, 0), ("product", 9, 2)] {
            builder
                .push(kind, Span::on_first_line(column, column + 1), child_count)
                .unwrap();
        }
        let tree: SpannedTree<&str> = builder.finish_tree().unwrap();
        assert_eq!(
            (*tree.root().kind(), tree.root().span()),
            ("product", Span::on_first_line(9, 10))
        );
        let children: Vec<SpannedNode<'_, &str>> = tree.root().children().collect();
        assert_eq!(
            children.iter().map(|child| *child.kind()).collect::<Vec<_>>(),
            ["sum", "c"]
        );
        assert_eq!(children[0].children().nth(1).unwrap().span(), Span::on_first_line(3, 4));
        assert!(children[1].is_leaf());
    }

    #[test]
    fn test_finishing_requires_exactly_one_tree() {
        let empty: SpannedForestBuilder<&str> = SpannedForestBuilder::new(NodeLimit::MAXIMUM);
        assert_eq!(empty.finish_tree().unwrap_err(), TreeError::EmptyTree);
        let mut builder: SpannedForestBuilder<&str> = SpannedForestBuilder::new(NodeLimit::MAXIMUM);
        builder.push("a", Span::on_first_line(1, 2), 0).unwrap();
        builder.push("b", Span::on_first_line(3, 4), 0).unwrap();
        assert!(matches!(
            builder.finish_tree().unwrap_err(),
            TreeError::UnattachedSubtree { .. }
        ));
    }

    #[test]
    fn test_errors_carry_the_span_of_the_node_that_failed() {
        let mut builder: SpannedForestBuilder<&str> = SpannedForestBuilder::new(NodeLimit::new(1));
        builder.push("a", Span::on_first_line(1, 2), 0).unwrap();
        let too_many: ParseError = builder.push("b", Span::on_first_line(3, 4), 0).unwrap_err();
        assert_eq!(too_many.kind(), &ParseErrorKind::TooManyNodes);
        assert_eq!(too_many.span(), Span::on_first_line(3, 4));
    }

    #[test]
    #[should_panic(expected = "a node must have its children pushed before it")]
    fn test_pushing_a_node_before_its_children_panics() {
        let mut builder: SpannedForestBuilder<&str> = SpannedForestBuilder::new(NodeLimit::MAXIMUM);
        let _unreached: Result<(), ParseError> = builder.push("sum", Span::on_first_line(5, 6), 2);
    }

    #[test]
    fn test_too_many_children_to_count_is_an_error() {
        let mut builder: SpannedForestBuilder<&str> = SpannedForestBuilder::new(NodeLimit::MAXIMUM);
        let error: ParseError = builder.push("a", Span::on_first_line(1, 2), usize::MAX).unwrap_err();
        assert_eq!(error.kind(), &ParseErrorKind::TooManyNodes);
        assert_eq!(error.span(), Span::on_first_line(1, 2));
    }

    #[test]
    fn test_nodes_are_copied_by_clone() {
        let mut builder: SpannedForestBuilder<&str> = SpannedForestBuilder::new(NodeLimit::MAXIMUM);
        builder.push("a", Span::on_first_line(1, 2), 0).unwrap();
        let tree: SpannedTree<&str> = builder.finish_tree().unwrap();
        let root: SpannedNode<'_, &str> = tree.root();
        #[expect(clippy::clone_on_copy, reason = "the `Clone` implementation itself is under test")]
        let copy: SpannedNode<'_, &str> = root.clone();
        assert_eq!(copy.span(), root.span());
    }
}
