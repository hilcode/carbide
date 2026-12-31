# Carbide Implementation Plan

This document outlines the high-level implementation strategy for **Carbide** (`carbide`). A minimal standalone environment comes first (Milestones 1-5); collections, host embedding, and genetic programming follow. Within that order, foundational and high-risk items are addressed before tooling.

---

## Architecture Risk Profile

| Component | Primary Risk Factors | Mitigation Strategy |
| :--- | :--- | :--- |
| **1. Type System & Arena Layout** | Racing registrations of one name; array index corruption during AST subtree mutation. | One `RwLock` over all registry state; only the registry creates `TypeId`s and only an `AstBuilder` makes an `AstBuffer` from scratch, and every `AstBuffer`, extracted and edited ones included, is validated as a whole tree; unit test coverage across 0, 1, and many fields. |
| **2. Parser** | Malformed input causing panics; imprecise error locations. | Source spans on every syntax node; tests over malformed input. |
| **3. Type Checker** | Accepting ill-typed programs; disagreeing with the types of GP-built trees. | Positive and negative tests per construct, including calls of functions that are not defined yet, and of a function by itself; the checker's rules become the reference for GP tree validity. |
| **4. Bytecode Compiler & VM Kernel** | Stack corruption; wrong static stack limits; arithmetic errors panicking. | Explicit opcode bounds checking; checked arithmetic returning `VmError`; tests of computed stack depths; isolated VM unit testing. |
| **5. Standalone CLI** | Results printed incorrectly (unboxed new-types, variant names). | `TypeId`-driven value printer; end-to-end tests in `tests/cli.rs`. |
| **6. Collections** | Ordering of keys; failure of lookups. | Tree-based `Map`/`Set` with a total order on values; lookups return `Option`. |
| **7. Host FFI & Panic Handling** | Native host panics unwinding through VM; state mutation side-effects. | `std::panic::catch_unwind`; strictly read-only `&HostContext` interface. |
| **8. AST Simplification Engine** | Infinite rewrite loops in user domain rules. | Static validation enforcing $\text{node\_count}(\text{replacement}) < \text{node\_count}(\text{target})$. |
| **9. Genetic Programming Engine** | Type mismatch after crossover; bloat explosion; excessively expensive candidates. | $O(1)$ `TypeId` matching invariant; soft parsimony pressure; gas limit with adaptive scaling. |
| **10. Parallel Rayon Evaluator** | Thread contention; memory thrashing. | Lock-free read-only host context; thread-local VM reuse (`map_init`). |
| **11. GP Domains & Champion Export** | Text format round-trip mismatches. | Round-trip property tests (`Text -> AST -> Text -> AST`). |

---

## Implementation Milestones

### Milestone 1: Core Type System & Vector Arena Layout (`carbide_types`, `carbide_tree`, `carbide_ast`)
**Focus**: Foundational type registry, new-types, and memory representation (Highest Risk).

- **Scope**:
  - Central `TypeRegistry` with 32-bit `TypeId` handles.
  - Thread-safe registration of primitive, new-type, struct, and enum types (one `RwLock` over all registry state).
  - Arena-allocated AST node storage (`AstBuffer`, `Vec<AstNode>`), stored in post-order with a child count and subtree size per node, and built by an `AstBuilder`, which guarantees a well-formed tree no larger than a configurable `NodeLimit`. The flat tree itself lives in `carbide_tree`, shared with the syntax trees of `carbide_parser`.
- **Expected Outcomes**:
  - Thread-safe registration verified under concurrent multi-threaded registration of one name.
  - Flat AST vector allocation with safe node handles (`NodeRef`), where a handle borrows its buffer, so it cannot outlive the buffer, and another buffer refuses it.
  - Unit tests covering cardinality edge cases (zero-field structs, new-types, multi-field product types).

### Milestone 2: S-Expression Lexer & Parser (`carbide_parser`)
**Focus**: Turning source text into a syntax tree.

- **Scope**:
  - Lexer for S-expressions, `#` comments, and typed literals.
  - Parser producing an untyped syntax tree with source spans, covering `new-type`, `struct`, `enum`, `function`, and body expressions.
- **Expected Outcomes**:
  - Malformed input returns descriptive errors with source locations and never panics.
  - Unit tests covering empty input, a single form, and multiple and deeply nested forms.

### Milestone 3: Name Resolution & Type Checker (`carbide_checker`, `carbide_ast`)
**Focus**: Producing typed ASTs from source (High Risk).

- **Decisions** (made while implementing; see DESIGN.md §3.7):
  - A definition can only use what is defined before it, functions as well as types, so definitions are checked in one pass and there is no search for call cycles.
  - Like the parser, the checker never recurses once per level of nesting.
- **Scope**:
  - `Module` representation: type definitions plus functions, each with an `AstBuffer` body.
  - Name resolution, explicit function signatures, and local type inference within bodies.
  - Rejection of definitions whose name is already defined, including the built-in functions and type constructors.
  - Calls name a `Callee`: a function of the module or a `Builtin`, the closed set of functions that the VM implements directly (the operators among them).
  - Field access resolution: the instance must be a struct that has the named field.
  - Rejection of recursion: a function can only call the functions defined before it (recursion support comes later).
  - Exhaustiveness checking of `match`, and rejection of unreachable arms.
- **Expected Outcomes**:
  - Every `AstNode` in a checked `Module` carries a correct `TypeId`.
  - Ill-typed programs are rejected with descriptive errors with source locations.
  - Unit tests covering modules with zero, one, and many definitions.

### Milestone 4: Compiler & VM Kernel (`carbide_compiler`, `carbide_vm`)
**Focus**: Linear compilation, VM operand stack, and safe execution (High Risk).

- **Decisions** (made while implementing; see DESIGN.md §6.1 and §6.2):
  - An instruction is 64 bits, so a variant index is 16 bits wide, and the checker rejects an enum with more than 65,536 variants.
  - Like the checker, the compiler never recurses once per level of nesting, and dropping a deeply nested value recurses only up to a fixed depth.
  - Since a function only calls the functions before it, the compiler knows what a call needs when it compiles it, and computes the stack limits in the same pass. Debug builds of the VM assert that neither stack outgrows its limit.
  - Syntax trees hold no source positions. The checker keeps them in a `SourceMap` beside the trees, and a runtime error names the function and node that failed, which the map turns into a line and column.
- **Scope**:
  - Linear $O(N)$ AST to bytecode compiler emitting 64-bit aligned instructions (`OpCode`).
  - Operand stack execution engine using unboxed `Value` representation.
  - Unboxed transparent new-type storage.
  - Instruction pointer and call frames.
  - Static computation of maximum call depth and operand stack size.
  - Checked arithmetic and `VmError` handling (no gas yet).
- **Expected Outcomes**:
  - Compilation is linear: a function compiles to at most 4 instructions per AST node and pattern node, plus its `Return` (8 for a `map` or `fold` node, added with Milestone 6).
  - Division or modulo by zero, `sqrt` of a negative number, and integer overflow return a `VmError` instead of panicking.
  - Stacks preallocated to the computed sizes never grow during execution.
  - Unit tests, written as `.cb` source, verifying arithmetic, control flow, function calls, and pattern matching across zero, single, and nested execution paths.

### Milestone 5: Standalone Environment (`carbide_cli`, `carbide_vm`)
**Focus**: Checking and running `.cb` programs from the command line.

- **Decisions** (made while implementing; see DESIGN.md §3.1 and §7):
  - Infinities and `NaN` are literals with names (`Float64_INFINITY`, `-Float32_INFINITY`, `Float64_NAN`), so that every result can be printed in Carbide syntax.
  - What counts as unprintable is in `carbide_types`, shared by the error messages of the CLI, the value printer of the VM, and the rules for names, which reject such characters. It follows Unicode's `Default_Ignorable_Code_Point` property, taken from `icu_properties`.
  - The command line is parsed with `clap`, which also provides help and version output.
- **Scope**:
  - `carbide check` and `carbide run`.
  - `TypeId`-driven printer for the result of `main`.
  - Rendering of parse, type, and runtime errors, the last with the line and column that the module's `SourceMap` gives for the failing node.
  - Escaping of unprintable characters, such as control characters and text direction overrides, in error messages. Several messages copy source text as it is (invalid escapes, malformed numbers, field accesses, and the names in a `NameError`), so a source file could send control sequences to the terminal. Escape them in one place, where a message is displayed, and leave quotes, backslashes, other non-ASCII text, and the zero-width joiners (allowed in names) alone.
- **Expected Outcomes**:
  - A `.cb` program runs end to end and prints its result in Carbide syntax.
  - End-to-end CLI tests covering successful runs and each class of error.

### Milestone 6: Collections (`carbide_types`, `carbide_parser`, `carbide_checker`, `carbide_compiler`, `carbide_vm`)
**Focus**: Persistent collections and optional values, and the interning of the types that they make.

- **Decisions** (made before starting; see DESIGN.md §3.8):
  - Collections are built-in type constructors, not user-defined generics. Each instantiation, such as `(List Float64)`, is monomorphized to a ground `TypeId`.
  - The types are `(List T)`, `(Map K V)`, `(Set T)`, and `(Option T)`. `Map` and `Set` are ordered trees (`imbl::OrdMap`, `imbl::OrdSet`), so iteration is deterministic. Keys of any type are allowed; floats are ordered by `total_cmp`, except for `NaN`s (see below).
  - Tuples are not part of the language yet. `Vector` is dropped: `List` is the one persistent sequence, and a cons list can be reconsidered when recursion arrives.
  - Operations that can find nothing (`List::get`, `Map::get`, `List::first`, `List::last`) return `Option`; no new `VmError` is needed.
- **Decisions** (made while implementing; see DESIGN.md §3.7 and §6.1):
  - A value can hold at most 2²⁴ values, counting nested ones, unless the VM is given another limit (`CarbideVm::with_value_limit`), and exceeding that is a `VmError`. It bounds the time that comparing and printing take, which shared parts would otherwise make unlimited.
  - There is one float zero: the VM turns `-0.0` into `0.0`, so a program cannot tell them apart, as `==` cannot.
  - All `NaN`s are one key, after every other float. `total_cmp` alone would order them by sign and payload, which a program cannot see.
  - `List::map` and the `fold`s compile to loops of instructions, with a backward jump. They can name any function or built-in function, but not a special form such as `list`.
  - `list` and `empty` are recognized by the head of a list and are not keywords, so variables may have these names. Functions may not.
  - Built-in functions on collections are qualified by their type (`Type::name`), so that no name is overloaded. The operators are the exception.
  - Dropping, ordering, and printing collections never recurse once per level of nesting.
- **Scope**:
  - `TypeKind::List`, `Map`, `Set`, and `Option`, interned structurally by the registry: one table from each `TypeKind` to its `TypeId`, under the registry's existing `RwLock`, with a read-lock fast path and a second lookup under the write lock.
  - Type syntax `(List T)`, `(Map K V)`, `(Set T)`, `(Option T)`, and the values `(empty Type)`, `(list element...)`, `(Option::Some value)`, and `(Option::None Type)`.
  - Built-in operations `List::size`, `get`, `first`, `last`, `append`, `prepend`, and `concat`; `Map::size`, `get`, `insert`, `remove`, and `contains`; `Set::size`, `insert`, `remove`, and `contains`; and `match` on `Option::Some` and `Option::None`.
  - `List::map`, `List::fold`, `Set::fold`, and `Map::fold` taking a statically resolved function name (no `lambda` or function values), executed by loops with direct calls. The named function must be defined before the function that uses it.
  - Printing of collections in Carbide syntax.
- **Expected Outcomes**:
  - Concurrent interning of one type from several threads yields one `TypeId`.
  - Unit tests over empty, single-element, and multi-element collections, in every crate that gains behaviour.
  - End-to-end CLI tests that run programs using each collection.

### Milestone 7: Host FFI & Panic Isolation (`carbide_parser`, `carbide_checker`, `carbide_compiler`, `carbide_vm`)
**Focus**: Native Rust function dispatch and host safety boundaries (Medium-High Risk).

- **Decisions** (made while implementing; see DESIGN.md §6.3):
  - The host's context type is a type parameter of `HostRegistry` and `BoundProgram`, not a concrete `HostContext`, so each embedding chooses its own. The interpreter loop does not see it: a run calls host functions through a crate-private trait object.
  - Host functions are bound to a program before it runs (`HostRegistry::bind`, which returns a `BoundProgram` that can run only that program), so a missing one, or one registered with another `HostSignature` than the program declares, is an error before the run rather than in the middle of it. The VM checks every result against the width-aware `HostType` of the signature. Host function signatures are limited to primitive types and their new-types until the VM can check structs, enums, and collections. `CarbideVm::execute` binds against an empty registry, so `carbide run` reports host calls as `UnboundHostFunction`.
  - A host function's failure is `VmError::HostFailure` and its panic is `VmError::HostPanic`, both naming the function.
  - `CallHost(u32)` takes its argument count from the program's host function entries instead of carrying it; the entries hold the signature that the module declares.
  - Host functions can be given to `map` and `fold` like any other function, by the call inside their loops.
- **Scope**:
  - `function-host` declarations in the parser and checker.
  - A `carbide run` command-line option that sets the VM's value limit (`CarbideVm::with_value_limit`).
  - `HostRegistry` for binding native Rust host functions (`OpCode::CallHost`).
  - Read-only context reference passing; the registry is `Send + Sync`.
  - Native panic catching (`std::panic::catch_unwind`) mapped to `VmError::HostPanic`.
- **Expected Outcomes**:
  - Deterministic, side-effect-free execution where host state is purely read-only.
  - Host panics caught cleanly without unwinding across VM boundaries or crashing execution threads.
  - FFI unit tests exercising zero-arg, single-arg, and multi-arg host function calls.

### Milestone 8: AST Simplification & Static Rule Validation (`carbide_ast`)
**Focus**: Expression reduction and rewrite loop prevention (Medium Risk).

- **Decisions** (made while implementing; see DESIGN.md §5.5):
  - A rule is a pair of `AstBuffer`s (`SimplificationRule`) in which every `Variable` node is a metavariable. The `(rule ...)` text syntax belongs to the domain specification work of Milestone 11; until then rules are built through the Rust API.
  - Validation lives in `carbide_ast`, not `carbide_checker`, so that an invalid rule cannot exist: `SimplificationRule::new` is the only way to make a rule and returns a `RuleError` unless the replacement is strictly smaller than the pattern (`<`, not `<=`; rules that keep the size, such as commuting operands, are left for later). It also rejects metavariables that the replacement copies more often than the pattern holds them (a copy of a big subtree would defeat the size limit), unbound or mistyped metavariables, a replacement of another type, a lone-metavariable pattern, and `let`/`match` in rules (so a moved subtree cannot be captured by a binder). `carbide_checker` has no part in it; `Simplifier` takes only rules.
  - Every rewrite, standard or user-defined, strictly shrinks the tree, so simplification must end and `Simplifier` needs no pass limit. It is a single bottom-up pass: the nodes that a rule builds are reduced right away, so no second pass is needed.
  - Simplification keeps the logical meaning of an expression, not floating-point quirks (`NaN`, infinities, the sign of zero); see DESIGN.md §5.5.
  - Constant folding gives the result that running the expression would (the VM and the simplifier share `CheckedInteger`, so `MIN % -1` is `0` in both). It leaves alone anything that would fail at run time.
- **Scope**:
  - Built-in algebraic reduction rules (identities, absorption, constant folding).
  - User-defined domain simplification rule registration.
  - Static size validation ($\text{node\_count}(\text{replacement}) < \text{node\_count}(\text{target})$).
- **Expected Outcomes**:
  - A single bottom-up pass of $O(N \cdot \text{rules})$ plus the reductions it makes, each of which shrinks the tree, with zero infinite rewrite loops.
  - Rejection of invalid expansion rules at domain initialization time with descriptive errors.
  - Unit tests verifying simplification on empty/identity expressions, single reductions, and deeply nested trees.

### Milestone 9: Strongly Typed Genetic Operations (`carbide_gp`, `carbide_vm`)
**Focus**: Type-safe AST crossover, mutation, and bloat control (Medium Risk).

- **Decisions** (made while implementing; see DESIGN.md §5.4.1 and §6.2):
  - Gas is a `Gas` newtype passed per run (`execute_with_gas`); `execute` stays unlimited. One unit per instruction; `map` and `fold` are loops of instructions, so each element that they go through costs gas. `CarbideVm::gas_used` reports the spend of the last run.
  - Valid offspring needs more than matching `TypeId`s: a moved subtree may use `let` or `match` variables that are not visible at its new place. Crossover is a swap that yields two offspring, and it takes a pair only if the free variables of both subtrees are visible, with the same types, at both places (so the union of the two sets, not the sets themselves, must be in scope at each). Mutation generates with every variable visible at the target, including `let` and pattern variables.
  - `Vocabulary::with_functions_of(module, target)` lets generated expressions call the functions of the module and its host functions. Of the module's own functions, only those defined before the one being evolved can be called. Nothing generates `map` or `fold` yet.
  - `Vocabulary::with_types` lets generation build values of the listed types: structs (and field access), every enum variant, new-types, `Option`s, and empty collections. Generated expressions still contain no `let` or `match` and do not take enums apart; seed programs may contain them and they are moved correctly.
  - `allow_operators` also turns conditionals off, because a restricted domain lists everything it may use except terminals. `with_conditionals(true)` brings them back. Milestone 11 decides how a domain file spells this.
  - Ephemeral constants exist for the numeric types and `Bool`, drawn from `ConstantRanges` (default -10 to 10). Gaussian perturbation applies to integer constants too, rounded and held within the type.
  - The adaptive gas limit stays what it was when no candidate of a generation succeeded; the median is taken over the successful ones only.
  - Randomness comes from `rand` (`StdRng`, with `rand_distr` for Gaussian noise) behind a seeded `RandomSource`. A seed repeats a run only for one version of `rand`.
- **To decide**: whether gas should also be charged by the size of the values that an instruction walks, such as a large key. One comparison costs one unit today, however long it takes.
- **Scope**:
  - $O(1)$ `TypeId` matching subtree crossover and mutation on `AstBuffer` arenas.
  - Restricted operator & terminal set filtering (`allow-operators`, `allow-terminals`) for domain-constrained seeding and mutation (e.g. `and`, `or`, `xor`, `not` and boolean inputs).
  - Ephemeral Random Constants (ERCs) and Gaussian noise perturbation.
  - Gas limit step counter (`gas_remaining -= 1`) and `VmError::GasExhausted` in `carbide_vm`.
  - Deciding how an evolved candidate, an `AstBuffer`, becomes part of a `Module`, which is what the compiler takes and only the checker makes.
  - A setting that decides whether unreachable `match` arms are an error. The checker rejects them, which may be too strict for genetic programming, where crossover and mutation can make an arm unreachable.
  - Investigating how long `match` checking takes for enums with many variants. Its time grows with the square of the number of arms, because each arm is checked against a copy of the rows before it, and `EnumDef::variant` finds each variant by a linear search. Measure it before changing either; this matters only if generated enums can have thousands of variants.
  - Soft parsimony pressure ($\lambda \times \text{node\_count}$) and Adaptive Dynamic Gas Scaling ($2.0 \times \text{MedianGas}$).
- **Expected Outcomes**:
  - 100% syntactically and semantically valid offspring produced across all crossover/mutation operations.
  - AST generation and mutation strictly respecting operator/terminal whitelists when configured.
  - Stable candidate size distribution under parsimony pressure without hard depth limits.
  - Adaptive gas limit scaling smoothly during evolution runs without exploding or collapsing.

### Milestone 10: Embarrassingly Parallel Fitness Evaluator (`carbide_gp`)
**Focus**: Multi-threaded Rayon execution and zero-allocation evaluation loops (Medium-Low Risk).

- **Scope**:
  - Rayon parallel iteration using `par_iter().map_init()`.
  - Reusable thread-local `CarbideVm` instances avoiding heap allocation thrashing.
  - Population fitness evaluation harness catching `VmError` aborts gracefully.
- **Expected Outcomes**:
  - Near-linear execution speedup across multi-core CPUs (8, 16, 64 cores).
  - Zero lock contention or data races during parallel population evaluation.
  - Resilient fitness aggregation assigning standard penalties to failed candidates.

### Milestone 11: GP Domains, Champion Export & Evolution CLI (`carbide_parser`, `carbide_checker`, `carbide_ast`, `carbide_cli`)
**Focus**: Domain specification files and champion code export (Low Risk).

- **Scope**:
  - GP domain forms (`function-target`, `allow-operators`, `allow-terminals`, `rule`).
  - Metavariables in `rule` forms are written with a `$` prefix, and a rule that contains a plain variable is an error. `SimplificationRule::new` treats every `Variable` node as a metavariable, so without this check a plain name such as `x` silently becomes a wildcard.
  - Champion export via `AstFormatter::to_cb_source`.
  - CLI commands for evolving and exporting candidate programs.
- **Expected Outcomes**:
  - Round-trip fidelity: an exported champion parses, checks, and runs with the same result.
  - Clean CLI user experience for domain loading and GP execution.

---

## To Consider Later

- **Configurable error widths**: an error shows at most 160 columns of its message and 160 of a source line.
- **Precompiled bytecode**: a host must be able to ship bytecode and `carbide_vm` without the front end. This needs a serialized form of `Program` with a format version, and validation when one is loaded, because the VM trusts its programs: it panics on an invalid one, and only debug builds check the stack limits. The type information that is needed to read results must be saved with the program, and so must its `SourceMap` if runtime errors are to show where they happened.
- **Benchmarking the cost of nested values**: every struct, enum, and collection value records how deeply it nests, so that only deeply nested values are dropped with a loop. Making a struct or enum value looks at each of its parts for this. When the VM benchmarks are written (DESIGN.md §10), measure what it costs, because genetic programming runs a great many evaluations.
- **Recursion** (DESIGN.md §3.7).
- **Operators on user-defined types**: the built-in functions accept only primitive types, so the operands of a new-type, struct, or enum must be taken apart with `match` first. Decide how operators work on custom types, together with how user code compares them (DESIGN.md §3.7).
- **Accessors for the parts of syntax nodes**: the number of children of a syntax tree node is only a convention of its `ExpressionKind` (`If` has three, `Let` one for each binding and then the body, `Match` the scrutinee and then one for each arm), so the checker indexes and zips `children()` itself. Accessors that pair each binding with its value and each arm with its body may be worth adding.
- **A work budget for `match` checking**: the time to check that a `match` is exhaustive and has no unreachable arm can grow exponentially with its size, so a contrived program can keep the checker busy for minutes. A budget that rejects such a `match` as too complex would bound this, but would also change which programs are valid.
- **Recursive types through collections** (DESIGN.md §3.8): `(struct Node (children (List Node)))` is rejected today.
- **Type names in rule errors**: `RuleError` shows types as `{:?}` of a `TypeId`, which prints an opaque number. Once a rule comes from a domain file (Milestone 11) and a type registry is at hand, the messages should name the types.
- **Error handling**: errors in `carbide_ast` and `carbide_types` carry raw values, so a message shows `NodePosition(3)` through `{:?}`. None of these reaches a user of the CLI, so this can wait until rule errors do (Milestone 11). Then decide on one approach: a `Display` for each such value, or errors that the CLI renders with the source span and type names at hand, as for the rule errors below.
- **Generating `let`, `match`, and non-empty collections**: generation builds structs, enums, new-types, `Option`s, and empty collections (with `Vocabulary::with_types`), but not `let`, `match` (taking an enum apart), or collections with elements.
- **Fallibility analysis**: inferring which expressions and functions can fail, so that simplification can preserve errors (DESIGN.md §5.5).
- **Lazy, memoized arguments**: only `and` and `or` leave an operand unevaluated; a call of a function evaluates all of its arguments first. Computing an argument on first use, and only once, would make `(f (/ 1i32 0i32))` succeed if `f` never uses its parameter. It needs no heap allocation if return values, constructor fields, and built-in operands are always computed, so that a pending argument never outlives the frame that created it. Open points: an argument that is passed on must refer back to its original slot, or it is computed twice; the static stack limits would become upper bounds rather than exact, because an argument can be computed deep inside the callee; and `map`, `fold`, and host calls must say what they compute up front.

---

## Quality Assurance & Coverage Floor

- **Code Coverage Ratchet**: Minimum coverage floors are tracked in `.coverage.properties` and enforced via `scripts/coverage-ratchet.sh` (`just coverage`). Any commit reducing coverage below the floor fails build validation.
- **Decomposed Logic**: Functions with branching logic are broken down into small, independently testable helper functions.
- **Boundary Testing**: All collection and control-flow tests explicitly cover zero items (empty case), single item, and multiple items.
