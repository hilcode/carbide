//! Parts that are added one at a time under distinct names.

use std::collections::HashSet;
use std::hash::Hash;

/// The parts that a definition has so far, whose names are distinct.
#[derive(Debug)]
pub struct PartList<Name, Part> {
    names: HashSet<Name>,
    parts: Vec<Part>,
}

impl<Name, Part> Default for PartList<Name, Part> {
    fn default() -> Self {
        Self {
            names: HashSet::new(),
            parts: Vec::new(),
        }
    }
}

impl<Name: Eq + Hash, Part> PartList<Name, Part> {
    /// The place for a part called `name`, or `None` if there is a part of that name already.
    pub fn vacant(&mut self, name: Name) -> Option<VacantPart<'_, Name, Part>> {
        if self.names.contains(&name) {
            return None;
        }
        Some(VacantPart { list: self, name })
    }

    #[must_use]
    pub(crate) const fn part_count(&self) -> usize {
        self.parts.len()
    }

    #[must_use]
    pub(crate) fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// The parts, in the order in which they were added.
    #[must_use]
    pub fn finish(self) -> Vec<Part> {
        self.parts
    }
}

/// A name that no part has yet. Nothing is added unless it is filled.
#[derive(Debug)]
pub struct VacantPart<'list, Name, Part> {
    list: &'list mut PartList<Name, Part>,
    name: Name,
}

impl<Name: Clone + Eq + Hash, Part> VacantPart<'_, Name, Part> {
    /// Adds the part that `part_of` makes of the name.
    pub fn fill(self, part_of: impl FnOnce(Name) -> Part) {
        self.list.names.insert(self.name.clone());
        self.list.parts.push(part_of(self.name));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parts_are_added_in_order_under_free_names() {
        let mut list: PartList<char, (char, u8)> = PartList::default();
        // A vacant part that is dropped adds nothing and leaves its name free.
        assert!(list.vacant('b').is_some());
        assert!(list.is_empty());
        list.vacant('b').unwrap().fill(|name: char| (name, 1));
        assert!(list.vacant('b').is_none());
        list.vacant('a').unwrap().fill(|name: char| (name, 2));
        assert!(!list.is_empty());
        assert_eq!(list.finish(), [('b', 1), ('a', 2)]);
    }
}
