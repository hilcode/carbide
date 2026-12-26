//! Whether the arms of a `match` cover every value, and whether each arm matches a value that no earlier arm does.
//!
//! Both are one question: is there a value that a query pattern matches and that no row of a table does? An arm is
//! the query against the arms before it, and a pattern that matches anything is the query against all arms.
//!
//! The rows and the query start with one column, for the value that is matched, and the search takes the first
//! column at a time. If the query names a constructor there, only that one is tried. If it matches anything and the
//! rows name every constructor of the type, each constructor is tried. The parts of a constructor that is tried
//! become the first columns. Otherwise only the rows that match anything can cover the column. A value is missed if
//! the columns run out with no rows left.

use crate::constructor::Constructor;
use crate::lookup::TypeLookup;
use carbide_ast::{ConstructorKind, MatchPattern, MatchPatternKind, MatchPatternRef};
use carbide_types::TypeId;
use std::collections::HashMap;
use std::iter::{repeat_n, RepeatN};
use std::marker::PhantomData;
use std::rc::Rc;

/// Marks the stacks that hold the cells of rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RowStack;

/// Marks the stacks that hold the types of columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ColumnStack;

/// A stack in the `StackArena` with the same `Tag`, given by the position of its top item, if it has one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct StackTop<Tag> {
    position: Option<usize>,
    arena: PhantomData<Tag>,
}

impl<Tag> StackTop<Tag> {
    const EMPTY: Self = Self::at(None);

    const fn at(position: Option<usize>) -> Self {
        Self {
            position,
            arena: PhantomData,
        }
    }

    const fn is_empty(&self) -> bool {
        self.position.is_none()
    }
}

/// The constructors of one type, in declaration order.
type ConstructorList = Rc<[Rc<Constructor>]>;

/// Holds stacks that share their lower parts, such as the columns of the rows of a table. Pushing onto one leaves
/// every other as it was.
struct StackArena<Tag, Item> {
    entries: Vec<(Item, StackTop<Tag>)>,
}

impl<Tag: Copy, Item: Copy> StackArena<Tag, Item> {
    const fn new() -> Self {
        Self { entries: Vec::new() }
    }

    fn push(&mut self, item: Item, below: StackTop<Tag>) -> StackTop<Tag> {
        self.entries.push((item, below));
        StackTop::at(Some(self.entries.len() - 1))
    }

    /// Pushes all of `items`, so that the first of them ends up on top.
    fn push_all(&mut self, items: impl DoubleEndedIterator<Item = Item>, below: StackTop<Tag>) -> StackTop<Tag> {
        items
            .rev()
            .fold(below, |top: StackTop<Tag>, item: Item| self.push(item, top))
    }

    /// How many items have been pushed and not dropped.
    const fn entry_count(&self) -> usize {
        self.entries.len()
    }

    /// Drops the items pushed since there were `entry_count` of them. No stack that holds one of them may be used
    /// again.
    fn truncate(&mut self, entry_count: usize) {
        self.entries.truncate(entry_count);
    }

    /// The top item of a stack that is not empty, and the stack below it.
    fn pop(&self, top: StackTop<Tag>) -> (Item, StackTop<Tag>) {
        self.entries[top.position.expect("every row has as many columns as there are types")]
    }
}

/// One column of a row: a pattern that names a constructor, or `None`, which matches every value.
type Cell<'pattern> = Option<(ConstructorKind, MatchPatternRef<'pattern>)>;

/// A row of a table.
type RowTop = StackTop<RowStack>;

/// The types of the columns of a table, with that of the first column on top.
type ColumnTop = StackTop<ColumnStack>;

/// One cell of a row, as the arena holds it.
#[derive(Clone, Copy)]
struct CellEntry<'pattern> {
    cell: Cell<'pattern>,
    /// Whether this cell and every cell below it match every value.
    catches_all: bool,
}

/// The rows of the tables. Each row is a stack of cells, with the first column on top.
struct RowArena<'pattern> {
    cell_arena: StackArena<RowStack, CellEntry<'pattern>>,
}

impl<'pattern> RowArena<'pattern> {
    const fn new() -> Self {
        Self {
            cell_arena: StackArena::new(),
        }
    }

    fn push(&mut self, cell: Cell<'pattern>, below: RowTop) -> RowTop {
        let catches_all: bool = cell.is_none() && self.catches_all(below);
        self.cell_arena.push(CellEntry { cell, catches_all }, below)
    }

    /// Pushes all of `cells`, so that the first of them ends up on top.
    fn push_all(&mut self, cells: impl DoubleEndedIterator<Item = Cell<'pattern>>, below: RowTop) -> RowTop {
        cells
            .rev()
            .fold(below, |top: RowTop, cell: Cell<'pattern>| self.push(cell, top))
    }

    /// The first cell of a row that has columns left, and the rest of the row.
    fn pop(&self, row: RowTop) -> (Cell<'pattern>, RowTop) {
        let (entry, below): (CellEntry<'pattern>, RowTop) = self.cell_arena.pop(row);
        (entry.cell, below)
    }

    /// Whether the row matches every value of its columns.
    fn catches_all(&self, row: RowTop) -> bool {
        row.is_empty() || self.cell_arena.pop(row).0.catches_all
    }
}

/// One node of an example value, which is written in prefix order.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Example {
    Anything,
    Constructed(Rc<Constructor>),
}

impl Example {
    /// Writes the pattern whose nodes are `examples`, in prefix order.
    fn render(examples: &[Self]) -> String {
        let mut text: String = String::new();
        // How many parts each constructor that is still open lacks.
        let mut open: Vec<usize> = Vec::new();
        for example in examples {
            if !text.is_empty() {
                text.push(' ');
            }
            match example {
                Self::Constructed(constructor) if !constructor.part_type_ids().is_empty() => {
                    text.push('(');
                    text.push_str(&constructor.to_string());
                    open.push(constructor.part_type_ids().len());
                    continue;
                }
                Self::Constructed(constructor) => text.push_str(&constructor.to_string()),
                // Never a name, so the example cannot be mistaken for a pattern that binds variables.
                Self::Anything => text.push_str("..."),
            }
            // A whole value was written, which may complete the constructors around it.
            while let Some(lacking) = open.last_mut() {
                *lacking -= 1;
                if *lacking > 0 {
                    break;
                }
                open.pop();
                text.push(')');
            }
        }
        text
    }
}

/// How many items the stacks held at one time, so that what was pushed since can be dropped.
#[derive(Clone, Copy)]
struct StackMark {
    cell_count: usize,
    type_count: usize,
}

/// A table that is still to be searched. The tables are searched last first, so when one is taken up, whatever
/// was added to the stacks after it was made belongs to tables that are done with.
struct Branch {
    /// The top cell of each row.
    rows: Vec<RowTop>,
    /// The row that the missed value has to match.
    query: RowTop,
    /// The types of the columns.
    columns: ColumnTop,
    /// The stacks as they were when this branch was made.
    mark: StackMark,
    /// How long the example was where this branch starts.
    example_length: usize,
    /// What this branch adds to the example.
    examples: Vec<Example>,
}

impl Branch {
    /// A branch that starts a search, when the stacks are at `mark`.
    fn start(rows: &[RowTop], query: RowTop, columns: ColumnTop, mark: StackMark) -> Self {
        Self {
            rows: rows.to_vec(),
            query,
            columns,
            mark,
            example_length: 0,
            examples: Vec::new(),
        }
    }
}

/// A table whose first column is being taken.
struct FirstColumn {
    /// The rows that start with a pattern that matches anything.
    wildcard_rows: Vec<RowTop>,
    /// The other rows, by the constructor that they start with.
    constructor_rows: HashMap<ConstructorKind, Vec<RowTop>>,
    /// The types of the other columns.
    remaining_columns: ColumnTop,
    /// How long the example is before this column.
    example_length: usize,
}

/// What is wrong with the arms of a `match`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CoverageFlaw {
    /// The arm at `position` matches no value that the arms before it miss.
    UnreachableArm { position: usize },
    /// No arm matches the values of the pattern `witness`.
    Uncovered { witness: String },
}

/// Decides how the arms of a `match` cover the values of the type that is matched.
pub(crate) struct MatchCoverage<'context> {
    lookup: TypeLookup<'context>,
    row_arena: RowArena<'context>,
    type_arena: StackArena<ColumnStack, TypeId>,
    /// The constructors of the types that have had a column so far.
    constructors: HashMap<TypeId, ConstructorList>,
}

impl<'context> MatchCoverage<'context> {
    /// The first arm that is unreachable, or else an example of a value of the type `matched_type_id` that none of
    /// `patterns` matches, or `None` if every arm is reachable and together they match every value.
    pub(crate) fn find_flaw(
        lookup: TypeLookup<'context>,
        patterns: &'context [MatchPattern],
        matched_type_id: TypeId,
    ) -> Option<CoverageFlaw> {
        let mut search: Self = Self {
            lookup,
            row_arena: RowArena::new(),
            type_arena: StackArena::new(),
            constructors: HashMap::new(),
        };
        let arm_rows: Vec<RowTop> = patterns
            .iter()
            .map(|pattern: &MatchPattern| search.row_arena.push(Self::cell(pattern.root()), StackTop::EMPTY))
            .collect();
        let anything: RowTop = search.row_arena.push(None, StackTop::EMPTY);
        let columns: ColumnTop = search.type_arena.push(matched_type_id, StackTop::EMPTY);
        // What every search starts from. Each one drops what the one before it added.
        let mark: StackMark = search.mark();
        for (position, &query) in arm_rows.iter().enumerate() {
            let first: Branch = Branch::start(&arm_rows[..position], query, columns, mark);
            if search.find_missed(first).is_none() {
                return Some(CoverageFlaw::UnreachableArm { position });
            }
        }
        let last: Branch = Branch::start(&arm_rows, anything, columns, mark);
        search
            .find_missed(last)
            .map(|example: Vec<Example>| CoverageFlaw::Uncovered {
                witness: Example::render(&example),
            })
    }

    /// An example of a value that the query of `first` matches and none of its rows does.
    fn find_missed(&mut self, first: Branch) -> Option<Vec<Example>> {
        let mut pending: Vec<Branch> = vec![first];
        let mut example: Vec<Example> = Vec::new();
        while let Some(branch) = pending.pop() {
            self.drop_since(branch.mark);
            example.truncate(branch.example_length);
            example.extend(branch.examples);
            // One such row covers the whole table, so there is nothing left to search.
            if branch.rows.iter().any(|&row: &RowTop| self.row_arena.catches_all(row)) {
                continue;
            }
            // Without columns, every row would have caught all, so there are none.
            if branch.columns.is_empty() {
                return Some(example);
            }
            self.split(&branch.rows, branch.query, branch.columns, example.len(), &mut pending);
        }
        None
    }

    const fn mark(&self) -> StackMark {
        StackMark {
            cell_count: self.row_arena.cell_arena.entry_count(),
            type_count: self.type_arena.entry_count(),
        }
    }

    /// Drops what was pushed onto the stacks since they were at `mark`.
    fn drop_since(&mut self, mark: StackMark) {
        self.row_arena.cell_arena.truncate(mark.cell_count);
        self.type_arena.truncate(mark.type_count);
    }

    fn cell(pattern: MatchPatternRef<'context>) -> Cell<'context> {
        match pattern.kind() {
            MatchPatternKind::Binding(_) => None,
            MatchPatternKind::Constructor(constructor_kind) => Some((*constructor_kind, pattern)),
        }
    }

    fn constructors_of(&mut self, type_id: TypeId) -> ConstructorList {
        let lookup: TypeLookup<'context> = self.lookup;
        Rc::clone(self.constructors.entry(type_id).or_insert_with(|| {
            Constructor::all_of_type(lookup, type_id)
                .into_iter()
                .map(Rc::new)
                .collect()
        }))
    }

    /// Takes the first column of a table, and leaves the tables that remain to be searched on `pending`.
    fn split(
        &mut self,
        rows: &[RowTop],
        query: RowTop,
        columns: ColumnTop,
        example_length: usize,
        pending: &mut Vec<Branch>,
    ) {
        let (type_id, remaining_columns): (TypeId, ColumnTop) = self.type_arena.pop(columns);
        let constructors: ConstructorList = self.constructors_of(type_id);
        let mut first_column: FirstColumn = FirstColumn {
            wildcard_rows: Vec::new(),
            constructor_rows: HashMap::new(),
            remaining_columns,
            example_length,
        };
        for &row in rows {
            match self.row_arena.pop(row).0 {
                None => first_column.wildcard_rows.push(row),
                Some((constructor_kind, _)) => first_column
                    .constructor_rows
                    .entry(constructor_kind)
                    .or_default()
                    .push(row),
            }
        }
        let tried: Vec<&Rc<Constructor>> = match self.row_arena.pop(query).0 {
            Some((named, _)) => constructors
                .iter()
                .filter(|constructor: &&Rc<Constructor>| constructor.kind() == named)
                .collect(),
            None if first_column.constructor_rows.len() == constructors.len() => constructors.iter().collect(),
            None => Vec::new(),
        };
        if tried.is_empty() {
            pending.push(self.default_branch(&first_column, query, &constructors));
            return;
        }
        // Last first, so that the constructors are tried in declaration order.
        for constructor in tried.into_iter().rev() {
            pending.push(self.constructor_branch(&first_column, query, constructor));
        }
    }

    /// The branch that tries no constructor, so that only the rows that match anything can cover the column.
    fn default_branch(&self, first_column: &FirstColumn, query: RowTop, constructors: &[Rc<Constructor>]) -> Branch {
        let remaining_rows: Vec<RowTop> = first_column
            .wildcard_rows
            .iter()
            .map(|&row: &RowTop| self.row_arena.pop(row).1)
            .collect();
        Branch {
            rows: remaining_rows,
            query: self.row_arena.pop(query).1,
            columns: first_column.remaining_columns,
            mark: self.mark(),
            example_length: first_column.example_length,
            examples: Self::missing(constructors, &first_column.constructor_rows),
        }
    }

    /// The branch for the values that `constructor` builds, whose parts become the first columns.
    fn constructor_branch(
        &mut self,
        first_column: &FirstColumn,
        query: RowTop,
        constructor: &Rc<Constructor>,
    ) -> Branch {
        let specialized: Vec<RowTop> = first_column
            .constructor_rows
            .get(&constructor.kind())
            .into_iter()
            .flatten()
            .chain(&first_column.wildcard_rows)
            .map(|&row: &RowTop| self.specialize(row, constructor))
            .collect();
        let specialized_query: RowTop = self.specialize(query, constructor);
        let columns: ColumnTop = self.type_arena.push_all(
            constructor.part_type_ids().iter().copied(),
            first_column.remaining_columns,
        );
        Branch {
            rows: specialized,
            query: specialized_query,
            columns,
            mark: self.mark(),
            example_length: first_column.example_length,
            examples: vec![Example::Constructed(Rc::clone(constructor))],
        }
    }

    /// An example for a column in which not every constructor is used: one that is not, if any are used.
    fn missing(constructors: &[Rc<Constructor>], used: &HashMap<ConstructorKind, Vec<RowTop>>) -> Vec<Example> {
        let unused: Option<&Rc<Constructor>> = constructors
            .iter()
            .find(|constructor: &&Rc<Constructor>| !used.contains_key(&constructor.kind()))
            .filter(|_| !used.is_empty());
        match unused {
            Some(constructor) => {
                let mut examples: Vec<Example> = vec![Example::Constructed(Rc::clone(constructor))];
                examples.resize(1 + constructor.part_type_ids().len(), Example::Anything);
                examples
            }
            None => vec![Example::Anything],
        }
    }

    /// The row that remains of `row` once it is known that its first value was built by `constructor`. The row
    /// must be able to match such a value: it starts with a wildcard or with a pattern that names `constructor`.
    fn specialize(&mut self, row: RowTop, constructor: &Constructor) -> RowTop {
        let (cell, below): (Cell<'context>, RowTop) = self.row_arena.pop(row);
        match cell {
            None => {
                let wildcards: RepeatN<Cell<'context>> = repeat_n(None, constructor.part_type_ids().len());
                self.row_arena.push_all(wildcards, below)
            }
            Some((_, pattern)) => self.row_arena.push_all(pattern.children().map(Self::cell), below),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ColumnStack, MatchCoverage, StackArena, StackTop};
    use crate::checker::Checker;

    const TYPES: &str = "(enum Color (Red) (Green) (Blue)) (new-type Wrapped Color) \
                         (struct Pair (a Color) (b Wrapped)) (enum Shape (Circle Int32) (Line Color Color) (Point)) \
                         (struct Tagged (a Int32) (b Color)) (struct Empty)\n";

    impl MatchCoverage<'_> {
        fn program(matched: &str, patterns: &[&str]) -> String {
            let arms: String = patterns
                .iter()
                .map(|pattern: &&str| format!("({pattern} 1i32)"))
                .collect();
            format!("{TYPES}(function f ((v {matched})) Int32 (match v {arms}))")
        }
    }

    #[test]
    fn test_exhaustive_matches() {
        let cases: [(&str, &[&str]); 9] = [
            ("Int32", &["x"]),
            ("Empty", &["Empty"]),
            ("Color", &["Color::Red", "Color::Green", "Color::Blue"]),
            ("Color", &["Color::Red", "other"]),
            ("Wrapped", &["(Wrapped c)"]),
            ("Pair", &["(Pair x y)"]),
            (
                "Pair",
                &["(Pair Color::Red x)", "(Pair x (Wrapped Color::Red))", "(Pair x y)"],
            ),
            ("Shape", &["(Shape::Circle r)", "(Shape::Line a b)", "Shape::Point"]),
            // The first arm has a wildcard where the others name every constructor.
            (
                "Pair",
                &[
                    "(Pair x (Wrapped Color::Red))",
                    "(Pair Color::Red y)",
                    "(Pair Color::Green y)",
                    "(Pair Color::Blue y)",
                ],
            ),
        ];
        for (matched, patterns) in cases {
            Checker::accept(&MatchCoverage::program(matched, patterns));
        }
    }

    #[test]
    fn test_missed_values_are_shown() {
        let cases: [(&str, &[&str], &str); 10] = [
            ("Color", &["Color::Red", "Color::Blue"], "Color::Green"),
            ("Shape", &["Shape::Point"], "(Shape::Circle ...)"),
            ("Shape", &["(Shape::Circle r)", "Shape::Point"], "(Shape::Line ... ...)"),
            (
                "Shape",
                &["(Shape::Circle r)", "(Shape::Line Color::Red b)", "Shape::Point"],
                "(Shape::Line Color::Green ...)",
            ),
            ("Wrapped", &["(Wrapped Color::Red)"], "(Wrapped Color::Green)"),
            (
                "Pair",
                &["(Pair Color::Red x)", "(Pair x (Wrapped Color::Red))"],
                "(Pair Color::Green (Wrapped Color::Green))",
            ),
            (
                "Pair",
                &[
                    "(Pair Color::Red x)",
                    "(Pair Color::Green x)",
                    "(Pair Color::Blue (Wrapped Color::Red))",
                ],
                "(Pair Color::Blue (Wrapped Color::Green))",
            ),
            (
                "Pair",
                &["(Pair x (Wrapped Color::Blue))"],
                "(Pair ... (Wrapped Color::Red))",
            ),
            (
                "Pair",
                &[
                    "(Pair x (Wrapped Color::Red))",
                    "(Pair Color::Red y)",
                    "(Pair Color::Green y)",
                    "(Pair Color::Blue (Wrapped Color::Green))",
                ],
                "(Pair Color::Blue (Wrapped Color::Blue))",
            ),
            // A column of a primitive type, which has no constructors.
            ("Tagged", &["(Tagged n Color::Red)"], "(Tagged ... Color::Green)"),
        ];
        for (matched, patterns, witness) in cases {
            let message: String = Checker::reject(&MatchCoverage::program(matched, patterns));
            assert!(
                message.ends_with(&format!(
                    "The `match` does not cover every case, for example `{witness}`"
                )),
                "{message}"
            );
        }
    }

    #[test]
    fn test_stack_arena_drops_what_was_pushed_last() {
        let mut arena: StackArena<ColumnStack, u8> = StackArena::new();
        let kept: StackTop<ColumnStack> = arena.push(1, StackTop::EMPTY);
        let entry_count: usize = arena.entry_count();
        arena.push_all([2, 3].into_iter(), kept);
        arena.truncate(entry_count);
        assert_eq!(arena.entry_count(), 1);
        assert_eq!(arena.pop(kept), (1, StackTop::EMPTY));
    }

    #[test]
    fn test_a_value_missed_after_other_branches_were_searched() {
        // The first two colors of the first field are covered, so their branches are searched first.
        let patterns: [&str; 4] = [
            "(Pair Color::Red x)",
            "(Pair Color::Green x)",
            "(Pair Color::Blue (Wrapped Color::Red))",
            "(Pair Color::Blue (Wrapped Color::Green))",
        ];
        assert!(Checker::reject(&MatchCoverage::program("Pair", &patterns))
            .ends_with("`(Pair Color::Blue (Wrapped Color::Blue))`"));
    }

    #[test]
    fn test_unreachable_arms_are_rejected() {
        // The position is that of the arm among the patterns.
        let cases: [(&str, &[&str], usize); 6] = [
            ("Int32", &["x", "y"], 1),
            ("Color", &["Color::Red", "Color::Red", "other"], 1),
            ("Color", &["Color::Red", "Color::Green", "Color::Blue", "other"], 3),
            ("Shape", &["(Shape::Circle r)", "other", "Shape::Point"], 2),
            (
                "Pair",
                &[
                    "(Pair Color::Red x)",
                    "(Pair Color::Red (Wrapped Color::Blue))",
                    "other",
                ],
                1,
            ),
            // No single earlier arm covers the last one, but together they do.
            (
                "Pair",
                &[
                    "(Pair x (Wrapped Color::Red))",
                    "(Pair x (Wrapped Color::Green))",
                    "(Pair Color::Red (Wrapped Color::Blue))",
                    "(Pair Color::Red y)",
                    "other",
                ],
                3,
            ),
        ];
        for (matched, patterns, position) in cases {
            let source: String = MatchCoverage::program(matched, patterns);
            let preceding: String = patterns[..position]
                .iter()
                .map(|pattern: &&str| format!("({pattern} 1i32)"))
                .collect();
            let start: String = format!("(match v {preceding}(");
            // The source has two lines, and the pattern follows the parenthesis that opens its arm.
            let column: usize = source.lines().nth(1).unwrap().find(&start).unwrap() + start.len() + 1;
            assert_eq!(
                Checker::reject(&source),
                format!(
                    "2:{column}: This `match` arm is unreachable, because the arms before it match every value that it \
                     matches"
                ),
                "{source}"
            );
        }
    }

    #[test]
    fn test_covering_arms_end_the_search() {
        // The first three arms cover every value. The fourth is found to be unreachable without going through the
        // cases of the other fields.
        const FIELDS: usize = 40;
        let fields: String = (0..FIELDS).map(|field: usize| format!("(f{field} Color)")).collect();
        let mut arms: String = String::new();
        for field in 0..FIELDS {
            for color in ["Red", "Green", "Blue"] {
                let parts: Vec<String> = (0..FIELDS)
                    .map(|part: usize| {
                        if part == field {
                            format!("Color::{color}")
                        } else {
                            format!("x{part}")
                        }
                    })
                    .collect();
                arms.push_str(&format!("((Wide {}) 1i32)", parts.join(" ")));
            }
        }
        let message: String = Checker::reject(&format!(
            "{TYPES}(struct Wide {fields}) (function f ((v Wide)) Int32 (match v {arms}))"
        ));
        assert!(message.contains("unreachable"), "{message}");
    }

    #[test]
    fn test_constructor_without_parts_is_shown_bare() {
        assert_eq!(
            Checker::reject("(enum E (A Int32 Int32) (B)) (function f ((e E)) Int32 (match e ((E::A x y) x)))"),
            "1:56: The `match` does not cover every case, for example `E::B`"
        );
    }

    #[test]
    fn test_deeply_nested_exhaustiveness() {
        const DEPTH: usize = 100_000;
        let mut source: String = String::from("(enum W0 (Yes) (No))");
        for level in 1..DEPTH {
            source.push_str(&format!("(new-type W{level} W{})", level - 1));
        }
        let opened: String = (1..DEPTH).rev().map(|level: usize| format!("(W{level} ")).collect();
        let closed: String = ")".repeat(DEPTH - 1);
        source.push_str(&format!(
            "(function f ((w W{})) Int32 (match w ({opened}W0::Yes{closed} 1i32)))",
            DEPTH - 1
        ));
        let message: String = Checker::reject(&source);
        assert!(message.ends_with(&format!("`{opened}W0::No{closed}`")));
    }
}
