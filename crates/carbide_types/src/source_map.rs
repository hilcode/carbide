use crate::name::FunctionName;
use crate::span::Span;
use carbide_tree::NodePosition;
use std::collections::HashMap;

/// A node of the body of a function.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeLocation {
    function: FunctionName,
    node: NodePosition,
}

impl NodeLocation {
    #[must_use]
    pub const fn new(function: FunctionName, node: NodePosition) -> Self {
        Self { function, node }
    }

    /// The function whose body the node is in.
    #[must_use]
    pub const fn function(&self) -> &FunctionName {
        &self.function
    }
}

/// Where in a source text the nodes of function bodies were written. It is kept beside the syntax trees, which hold
/// no positions, so that a tree that no source text has been written for needs no map.
#[derive(Debug, Clone, Default)]
pub struct SourceMap {
    functions: HashMap<FunctionName, Vec<Span>>,
}

impl SourceMap {
    /// Adds the body of `function`, given the span of each of its nodes at the position of that node.
    pub fn add_function(&mut self, function: FunctionName, node_spans: Vec<Span>) {
        self.functions.insert(function, node_spans);
    }

    /// Where the node at `location` was written, if the map has that node.
    #[must_use]
    pub fn span_of(&self, location: &NodeLocation) -> Option<Span> {
        let node_spans: &Vec<Span> = self.functions.get(&location.function)?;
        location.node.select(node_spans).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_a_node_is_found_by_its_function_and_position() {
        let (first, second): (FunctionName, FunctionName) = (
            FunctionName::new("first").unwrap(),
            FunctionName::new("second").unwrap(),
        );
        let mut source_map: SourceMap = SourceMap::default();
        source_map.add_function(
            first.clone(),
            vec![Span::on_first_line(1, 2), Span::on_first_line(3, 4)],
        );
        source_map.add_function(second.clone(), vec![Span::on_first_line(5, 6)]);
        let span_of: fn(&SourceMap, &FunctionName, u32) -> Option<Span> =
            |source_map: &SourceMap, function: &FunctionName, node: u32| {
                source_map.span_of(&NodeLocation::new(function.clone(), NodePosition::at(node)))
            };
        assert_eq!(span_of(&source_map, &first, 1), Some(Span::on_first_line(3, 4)));
        assert_eq!(span_of(&source_map, &second, 0), Some(Span::on_first_line(5, 6)));
        assert_eq!(span_of(&source_map, &second, 1), None);
        assert_eq!(span_of(&source_map, &FunctionName::new("third").unwrap(), 0), None);
    }
}
