# Carbide (`carbide`) — Architecture & Design Document

## 1. Overview & Core Philosophy

**Carbide** (CLI: `carbide`, file extension: `.cb`) is a high-performance, statically typed functional language and Virtual Machine designed specifically for **Strongly Typed Genetic Programming (STGP)** and high-speed **Game AI runtime deployment**.

Carbide combines S-expression syntax, an explicit FP type system (Sum & Product Algebraic Data Types), persistent immutable data structures, and an indexed Bytecode VM. The S-expression syntax was chosen because it is simple to parse and execute; Carbide does not aim to be a Lisp dialect.

Carbide is first a **standalone language environment**: `.cb` programs are checked and run from the command line (§7). Genetic programming and game engine embedding build on the same language core.

```mermaid
flowchart LR
    subgraph Phase 1: Genetic Programming Evolution Run
        Seed[Seed AST / Generator] --> Pop[In-Memory Population]
        Pop --> Crossover["Type-Safe AST Crossover & Mutation<br/>(O(1) TypeId Matching)"]
        Crossover --> Compile["Linear AST -> Bytecode Compiler<br/>(< 1 microsec / tree)"]
        Compile --> ParallelVM["Parallel Rayon VM Evaluation<br/>(Gas Step Limits, Send + Sync)"]
        ParallelVM --> Fitness[Fitness Evaluation Loop]
        Fitness -->|Next Gen| Crossover
    end
    
    subgraph Phase 2: Champion Deployment
        Fitness -->|Champion Evolved| Champion[Champion AST]
        Champion --> Export["AstFormatter -> Champion.cb Source"]
        Champion --> Embed["Embed Bytecode VM -> Game Engine Loop"]
    end
```

### Core Design Principles

1. **VM Runtime Speed Priority**: Compile-time work is paid once; VM execution is paid on every loop iteration. All dynamic type-checking, string lookups, and environment resolution are 100% eliminated before execution starts.
2. **Type-Safe Genetic Operations**: Every AST node carries a 32-bit `TypeId` tag. Subtree crossover and mutation operate on $O(1)$ type matching, ensuring 100% of generated offspring are syntactically and semantically valid.
3. **In-Memory Programmatic ASTs**: Genetic operations operate directly on flat array-indexed AST nodes (`Vec<AstNode>`). Text parsing (`Text -> AST`) occurs only when loading or exporting `.cb` source files.
4. **Bounded & Safe Execution**: Programs cannot recurse (for now), so every program terminates. The only runtime failures in the core language are arithmetic errors and a value that grows too large (§6.2). Genetic programming adds a Gas / Step Limit, so excessively expensive candidate S-expressions abort safely without stalling the GP run or game host.
5. **Zero GC Pauses**: All values and containers are strictly immutable, forming a Directed Acyclic Graph (DAG). Persistent containers (`imbl` crate) and stack-allocated `SmolStr` operate via reference counting (`Arc`), eliminating traced garbage collection pauses entirely.
6. **Thread-Safe Embarrassingly Parallel Evaluation**: VM execution environments are `Send + Sync` and lock-free, allowing Rayon to evaluate candidate populations across 8, 16, or 64 CPU cores with linear speedup.

---

## 2. Terminology

| Term | Meaning |
| :--- | :--- |
| **S-Expression** | Lisp-style nested expression syntax: `(function-name arg1 arg2 ...)`. |
| **STGP** | **Strongly Typed Genetic Programming**: Evolving tree-based programs where every node has a known static type. |
| **Crossover** | Swapping subtrees between two parent ASTs to produce offspring. |
| **Mutation** | Replacing a subtree of type $T$ with a randomly generated valid subtree of type $T$. |
| **`TypeId`** | A 32-bit integer handle assigned by `TypeRegistry` representing a unique primitive, ADT, or composite type. |
| **`AstNode`** | A flat, array-indexed AST node in a `Vec<AstNode>` arena buffer. |
| **Gas Limit** | The maximum number of VM instructions a candidate program is allowed to execute during fitness evaluation. |
| **Champion Export** | Formatting an in-memory evolved AST into clean, indented `.cb` source code via `AstFormatter`. |

---

## 3. Type System & Data Representation

### 3.1 Primitive Types & Literal Syntax
Carbide primitives mirror Rust's core bit-width types. Literals carry explicit or unambiguous type suffixes:

| Type | Type Identifier | Literal Example | Internal Storage |
| :--- | :--- | :--- | :--- |
| **Void** | `Void` | `()` | 0 bytes (`()`) |
| **Boolean** | `Bool` | `true`, `false` | `bool` (`u8`) |
| **Integers** | `Int8`..`Int128`, `Word8`..`Word128` | `42i32`, `-10i64`, `255u8` | Primitive ints |
| **Floats** | `Float32`, `Float64` | `3.14159f64`, `1.0f32` | `f32` / `f64` |
| **Char** | `Char` | `'a'`, `'\n'` | Unicode `char` (`u32`) |
| **String** | `String` | `"hello world"` | `SmolStr` (Inline $\le 23$ bytes, `Arc<str>` fallback) |

#### Lexical Rules
* Words are separated only by whitespace and parentheses. Quotes and `#` do not end a word, so `don't` and `a"b"` are single, invalid names; write `a "b"`.
* A word starting with an ASCII digit (`0` to `9`), optionally after `+` or `-`, is a number. `true`, `false`, and the named floats below are literals, so, like a number, none of them is a name. Any other word is a name.
* Every number carries a type suffix; an unsuffixed number is an error. Integer literals must fit their type. A float literal with digits must be finite, and one that is not written as zero must not round to zero (`1e-999f64` is out of range). A leading sign is part of the literal. There is only one float zero (§3.7), so `-0.0f64`, `+0.0f64`, and `0.0f64` are the same value. A `-` on an unsigned literal is always an error, even on zero (`-0u8`).
* Integers may be written in binary (`0b1010u8`), octal (`0o17i32`), or hexadecimal (`0xFFu8`). The value must fit the type, so `0xFFi8` is out of range and `-0x80i8` is not.
* The floats that have no digits are written by name: `Float32_INFINITY`, `Float64_INFINITY`, `Float32_NAN`, and `Float64_NAN`, each with an optional leading sign, which has no effect on a `NaN`.
* Digits may be separated by `_` after the first (`1_000_000i64`, `0b1111_0000u8`).
* Floats are decimal, may have an exponent (`1e-3f64`), and may omit the fraction (`2f64`). A fraction needs digits on both sides of the point: `0.5f64`, not `.5f64`.
* String and character literals support the escapes `\n`, `\r`, `\t`, `\0`, `\\`, `\'`, `\"`, and `\u{...}`. They may not contain a raw line feed.
* A string or character literal must be followed by whitespace, a parenthesis, or the end of the text, as a word is: `"a"b` and `"a""b"` are errors.
* Lists and field accesses may nest as deeply as memory allows. The lexer, the form reader, and the parser keep their pending work on a stack of their own, and the syntax tree stores expressions and patterns flat, in post-order, so nothing recurses once per level.
* Source text is UTF-8 without a byte order mark; a leading one is an error. Whitespace is any Unicode whitespace. The only line ending is a line feed (`\n`), so CRLF works too. A carriage return on its own is whitespace that does not end a line, or a comment.
* Names consist of the characters that may continue a Unicode identifier (`XID_Continue`: letters, digits, combining marks, and `_`, among others) and `- + * / % < > = ! ?`. They cannot start with a combining mark, and they cannot hold an unprintable character (§7), such as a Hangul filler, even where Unicode allows it in an identifier. The zero-width non-joiner and joiner (U+200C, U+200D) are allowed, because some scripts need them to spell words correctly, so two names can look alike and still differ. Names are compared in normalization form C, so a precomposed `é` and an `e` followed by a combining accent are the same name.
* Types and constructors start with an uppercase or titlecase letter, including the primitive types; nothing else does. Many scripts, such as Chinese, Arabic, Hebrew, and Devanagari, have no case, so their letters can start other names but not the name of a type or constructor. Struct, enum, and variant names are therefore capitalized, while function, field, parameter, and variable names are not. Literal suffixes are part of the literal and stay short: `i32` marks an `Int32`, `u8` a `Word8`, and `f64` a `Float64`.
* A qualified name is `Type::name`: an enum constructor, such as `Shape::Circle`, or a built-in function on a collection, such as `List::size`. The case of `name` tells them apart. Programs cannot define qualified functions of their own.
* There is no overloading of function names: a built-in function on collections works on one kind of collection. The operators are the exception (§3.7).
* `.` is never part of a name. It is reserved for field access (§3.3).
* `#` at the start of a token starts a comment that runs to the end of the line.
* `Void` has exactly one value, written `()`; `()` is not a type name.
* `new-type`, `struct`, `enum`, `function`, `function-host`, `let`, `if`, and `match` are reserved words.

### 3.2 String Storage: `SmolStr`
Identifiers, symbols, and string literals use `SmolStr`:
* **Small Strings ($\le 23$ bytes)**: Stored inline on the stack inside a 24-byte struct. Zero heap allocations, zero atomic ref-count overhead, $O(1)$ memcpy clone.
* **Large Strings ($> 23$ bytes)**: Automatically spill over to an immutable `Arc<str>`.

### 3.3 Algebraic Data Types (Sum & Product Types)

#### Product Types (Structs)
```lisp
# Struct Definition
(struct Point2D
  (x Float64)
  (y Float64))

# Instantiation
(Point2D 10.0f64 20.0f64)
```

#### Sum Types (Enums)
An enum has at least one variant, because a type without variants would have no values, and at most 65,536, so that a VM instruction can name a variant (§6.1).

```lisp
# Enum Definition
(enum Shape
  (Circle Float64)
  (Rectangle Float64 Float64)
  (Point))

# Pattern Matching
(let ((s (Shape::Circle 5.0f64)))
  (match s
    ((Shape::Circle r) (* 3.14159f64 (* r r)))
    ((Shape::Rectangle w h) (* w h))
    (Shape::Point 0.0f64)))
```

#### New-Types
A new-type is a distinct type that wraps exactly one value of another type, and new-types may be nested:

```lisp
# New-Type Definitions
(new-type Uuid String)
(new-type UserId Uuid)

# Instantiation & Nesting
(let ((id (UserId (Uuid "550e8400-e29b-41d4-a716-446655440000"))))
  id)
```

A new-type has no fields, so the only way to reach the wrapped value is to match on it. A struct with one field is not a new-type: its field has a name and is accessed like any other struct field.

**Type System & Runtime Mechanics:**
- **Distinct Type IDs**: In `TypeRegistry`, `UserId`, `Uuid`, and `String` each receive a distinct 32-bit `TypeId`. This enforces strict type safety during STGP crossover/mutation (e.g. an AST node expecting a `UserId` cannot be substituted with a generic `String` or `Uuid`).
- **Transparent Runtime Storage**: At the VM runtime layer a new-type costs nothing: its values are stored as the wrapped value, while compile-time AST checking enforces type identity. Single-field structs may be stored the same way, since programs cannot observe it.
- **Nested Patterns**: One pattern can unwrap several levels:
  ```lisp
  (match user_id
    ((UserId (Uuid raw_str)) raw_str))
  ```
- **Field Access**: Structs, but not new-types, give access to their fields by name:
  ```lisp
  line.start.x                           # the field `x` of `line.start`
  ```
  The form is `variable.field(.field)*`, written without whitespace. Unlike in Haskell, `.` is not a function or operator but part of the syntax. Only a variable can start an access (`Color.x` is an error, since only types and constructors are capitalized), so the result of an expression must first be bound with `let`, and a field cannot be called.
- **Cycle Prevention**: Only the `TypeRegistry` creates `TypeId`s, and a type can refer only to types already registered, so a type cannot contain itself (e.g., `(struct Node (next Node))`) and there are no forward references. A type that contains itself through a collection, such as `(struct Node (children (List Node)))`, is rejected for now as well, because such a type is only useful with recursion (§3.7).


### 3.4 Central `TypeRegistry` & 32-bit `TypeId`
Every distinct type in Carbide—primitives, ADTs, and the built-in collection and option types `(List T)`, `(Map K V)`, `(Set T)`, and `(Option T)`—is interned in a central `TypeRegistry` and assigned a compact 32-bit integer `TypeId`:

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TypeId(u32);
```

There is exactly one `TypeRegistry` in a program, so every `TypeId` comes from it and refers to a type in it; nothing checks that a `TypeId` belongs to a particular registry. Only the `TypeRegistry` creates `TypeId`s, and the number inside is not accessible: the registry looks types up by `TypeId`, and a `TypeId` is otherwise only compared and copied. The primitive types have the constants `TypeId::VOID`, `TypeId::BOOL`, and so on.

#### Ground Type Monomorphization
To guarantee $O(1)$ type matching during STGP crossover without runtime unification overhead, **generic container instantiations are monomorphized into ground types** during domain library loading. For example, `(List Float64)` and `(List UserId)` receive distinct, monomorphized `TypeId` values. Un-instantiated generic parameters do not exist in candidate programs during GP runs.

#### Thread-Safe `TypeRegistry` & Concurrent Interning
Container types such as `(List Float64)` are interned: dynamic registration during population seeding or mutation is thread-safe, and a type that already exists is found under a read lock.

1. **Structural Interning**: A container type is uniquely identified by its kind and the `TypeId`s of its parameters, for example `List(TypeId_1)` or `Map(TypeId_1, TypeId_2)`. The registry keeps one table from each such `TypeKind` to its `TypeId`.
2. **One Lock**: All of the registry's tables live in one struct behind one `RwLock`, so they cannot disagree. One of them is indexed by `TypeId`, and a new type's `TypeId` is its position there. A lookup first takes the read lock; only a new type takes the write lock, and it looks again there, because another thread may have registered the type in the meantime:
   ```rust
   fn get_or_register(&self, type_kind: TypeKind) -> TypeId {
       if let Some(&existing_type_id) = self.read().interned_types.get(&type_kind) {
           return existing_type_id;
       }
       self.write().intern(type_kind) // looks up again, then allocates
   }
   ```
3. **Cross-Candidate Uniformity**: Because interning is deterministic and shared across threads, any candidate AST in the population that creates or expects `(List Float64)` receives the exact same `TypeId` handle.
4. **Parallel AST Mutation**: Population generation, mutation, and compilation run 100% concurrently across Rayon worker threads without blocking or requiring serial execution.



### 3.5 Domain Specification & Candidate `function-target` (Named Return Types)
A domain definition file (`library.cb`) defines available building blocks and specifies the target candidate prototype signature using `function-target`.

The candidate `main` function **must return a named type** (e.g. primitive `Float64`/`Bool`, named `struct`, named `enum`, or explicit collection such as `(List T)`). 

```lisp
# library.cb - Complete Domain Specification

# 1. Types & Data Structures
(struct GameState (enemy_distance Float64) (health Float64) (ammo Int32))
(struct AIActionResult (action Command) (confidence Float64)) # Named product type for multi-value main returns!
(enum Command (Attack Int32) (Retreat) (HoldPosition))

# 2. Target Prototype Specification (Target Candidate 'main')
# Syntax: (function-target function_name ((param_name ParamType) ...) ReturnType)
(function-target main ((state GameState)) AIActionResult)
```

When the VM evaluates a candidate program, the resulting value left on the stack is checked against `ReturnType` and returned directly to the host caller.

### 3.6 Restricted Operator & Terminal Sets (Function Whitelisting)

To support specialized genetic programming tasks (such as boolean logic synthesis, symbolic regression over restricted operators, or domain-constrained AI), Carbide domain specifications allow users to restrict the allowable set of operators, functions, and terminal inputs.

#### Configuration in `.cb` Domain Specification
Users can explicitly declare a whitelist of allowed functions/operators and terminal inputs:

```lisp
# library.cb - Restricted Boolean Logic Domain Example

# 1. Target candidate signature taking boolean inputs
(function-target synthesize-circuit ((in0 Bool) (in1 Bool) (in2 Bool)) Bool)

# 2. Whitelist allowed operators
(allow-operators (and or xor not))

# 3. Whitelist allowed terminal inputs
(allow-terminals (in0 in1 in2))
```

#### Generator & Mutation Mechanics
* **Filtered Grammar Seeding**: When seeding candidate AST populations or generating random subtrees during mutation for target type `T`, the generator samples exclusively from the whitelisted operators and terminals.
* **Type-Safe Operator Selection**: Only whitelisted operators whose output `TypeId` matches `T` are considered during AST tree construction.
* **Crossover Preservation**: Subtree crossover ($O(1)$ `TypeId` matching) preserves the restricted operator set, as offspring subtrees inherit only operators present in parent trees.

---

### 3.7 Front End: From Source Text to Typed AST

Source text reaches the VM in stages:

`Text -> syntax tree (with source spans) -> name resolution & type checking -> typed AstBuffer -> bytecode`

* **`carbide_parser`** turns text into an untyped syntax tree. Every syntax node carries its source span for error messages. Parsing stops at the first error it finds. That is not always the first one in the source: the whole text is split into tokens and nested into lists before any form is interpreted, so a malformed token or an unbalanced parenthesis is reported before an earlier form that is wrong in another way. Also, a form is checked before the forms inside it, so a malformed binding name or pattern is reported before an error in an earlier-written body. Function bodies and patterns are stored flat, in post-order, like an `AstBuffer`, so they nest without limit. The accepted forms are:
  ```lisp
  (new-type Name Type)
  (struct Name (field Type)...)
  (enum Name (Variant Type...)...)
  (function name ((parameter Type)...) ReturnType body)
  (function-host name ((parameter Type)...) ReturnType)

  variable.field                         # field access
  (let ((name value)...) body)
  (if condition consequent alternative)
  (match scrutinee (pattern body)...)
  (function argument...)                 # call of a function or a built-in function
  (Constructor argument...)              # new-type, struct, or enum value
  Constructor                            # same as (Constructor)
  (empty Type)                           # the empty List, Map, or Set of that type
  (Option::None Type)                    # the absent value of the Option type with that element type
  # A pattern is a variable name, Constructor, or (Constructor pattern...).
  # Constructor in a pattern is the same as (Constructor).
  # A Type is a name, or a name applied to types, such as (List Float64) or (Map String (Set Int32)).
  ```
* **`carbide_checker`** resolves names, checks types, and builds a **`Module`**: type definitions plus functions, each with its own `AstBuffer` body. Only the checker can make a `Module`, so one that exists has been checked. Every `AstNode` receives its `TypeId` here.
* **Host functions**: `function-host` declares a function that the embedding host implements (§6.3), with a signature and no body. Its parameter and return types must be primitive types or new-types of them (§6.3). It shares one namespace with the program's own functions, so a name cannot be declared twice, nor be the name of a built-in function. A call of it looks like any other call, and the checker records it as a `Callee::Host` and lists the declarations in `Module::host_functions`. A host function cannot call back into the program.
* **Order of definitions**: A definition can only use what is defined before it. A type can refer only to earlier types (§3.3), and a function can use only earlier types and call only earlier functions, host functions among them. The same holds for a function named in `map` or `fold`.
* **The typed tree**: A `let` with several bindings becomes one `Let` node for each, with the value and the rest as its children. Struct, new-type, and enum values are `Construct` nodes, and a field access holds the index of its field. A `Match` node holds one `MatchPattern` for each arm, a typed tree stored flat like an `AstBuffer`, and its children are the scrutinee and the bodies of the arms. A `match` must be exhaustive, and every arm must match some value that the arms before it do not. Both are checked without recursion too, and the error for a missing case shows an example of a value that no arm matches.
* **Annotations**: Function parameter and return types are written explicitly. Types inside function bodies are inferred locally.
* **Scoping**: The bindings of one `let` do not see each other. A name cannot be defined while it is already in scope, so there is no shadowing: not by `let`, not by pattern variables, and not of parameters.
* **Built-in functions**: Operators such as `+` are ordinary calls, not a separate form. The functions that the VM implements directly form a closed set, the `Builtin` enum, and a `Call` node names a function of the module, a `Builtin`, or a `CollectionFunction`, one of the built-in functions on collections below (its `Callee`). The checker knows `+ - * / %` (two numbers of one type), `sqrt` (one float), `< <= > >=` (two numbers or characters of one type), `== !=` (two values of one primitive type; floats follow IEEE 754, so `NaN` is not equal to itself), `and or xor` (two `Bool`s), and `not` (one `Bool`). `and` and `or` short-circuit: the second operand is only evaluated if the first does not decide the result. Every other call evaluates all of its arguments first. Floats have one zero, without a sign: a `-0.0`, whether written or computed (also by a result too small to be told apart from zero), is `0.0`. So `(/ 1.0f64 -0.0f64)` is `Float64_INFINITY`, where IEEE 754 gives the negative infinity. There are no implicit conversions, and a function cannot be given the name of a built-in function. The operators are the only overloaded names: each works on several primitive types, but both of its operands must be of the same one.
* **Errors**: Checking stops at the first error, as parsing does, and every error carries a source span.
* **Source map**: The typed tree holds no source positions, so trees compare by what they do. Instead the `Module` keeps a `SourceMap` beside its trees: for each function, the span of every node of its body, in the order of their positions (`NodePosition`). Every node of a `let` with several bindings has the span of the whole `let`, and patterns are not in the map. A tree that was not parsed, such as one built by genetic programming, has a map once it has been formatted (§5.7) and parsed again, so no node ever has to say that it has no position.
* **No recursion (for now)**: Because a function can call only the functions before it, the call graph has no cycles, and the checker has no search for them to do. A function that calls itself is reported as unsupported recursion. This guarantees termination and makes maximum stack depths computable before execution (§6.2). Support for recursion will be added later.
* **Collections**: `(List T)`, `(Map K V)`, `(Set T)`, and `(Option T)` are built-in type constructors (§3.8). They are written with `(empty Type)`, `(list element...)`, `(Option::Some value)`, and `(Option::None Type)`, and each use is instantiated to a ground type (§3.4). `Option::Some` and `Option::None` may be matched like the variants of any other enum: `(match found ((Option::Some value) value) (Option::None 0.0f64))`. The names `List`, `Map`, `Set`, and `Option` cannot be given to user-defined types.
* **Built-in operations on collections**. Like the operators, they are built-in functions and cannot be redefined.

  | Function | Applies to | Result |
  | :--- | :--- | :--- |
  | `(list element...)` | one or more elements of one type | `(List T)` |
  | `(List::size list)`, `(Map::size map)`, `(Set::size set)` | the named kind of collection | `Word64` |
  | `(List::get list index)` | `(List T)` and a `Word64` | `(Option T)` |
  | `(List::first list)`, `(List::last list)` | `(List T)` | `(Option T)` |
  | `(List::append list element)`, `(List::prepend list element)` | `(List T)` and a `T` | `(List T)` |
  | `(List::concat list list)` | two `(List T)` | `(List T)` |
  | `(Map::get map key)` | `(Map K V)` and a `K` | `(Option V)` |
  | `(Map::insert map key value)` | `(Map K V)`, a `K`, and a `V` | `(Map K V)` |
  | `(Map::remove map key)` | `(Map K V)` and a `K` | `(Map K V)` |
  | `(Map::contains map key)` | `(Map K V)` and a `K` | `Bool` |
  | `(Set::insert set element)`, `(Set::remove set element)` | `(Set T)` and a `T` | `(Set T)` |
  | `(Set::contains set element)` | `(Set T)` and a `T` | `Bool` |

  Collections are persistent: every operation returns a new collection and leaves its arguments unchanged. The only run-time failure here is that adding to a collection would make a value too large (§6.2). A lookup that finds nothing returns `Option::None`, `Map::insert` replaces the value of an existing key, and `Map::remove` or `Set::remove` of something missing returns the collection unchanged.
* **Ordering of keys**: A `Map` and a `Set` are ordered trees, so iterating over them is deterministic, which genetic programming needs to reproduce results. Keys may have any type. Values are ordered structurally: numbers by value (floats by IEEE 754 `totalOrder`, except that every `NaN` is the same key, which comes after every other float), characters by code point, strings bytewise, `false` before `true`, structs field by field, enum values by variant and then payload, and collections element by element. Values may share parts, and comparing two of them looks into each pair of nested parts only once. The size limit of a value (§6.2) bounds the time that a comparison takes. This is independent of `==`, which compares only primitives. How comparison of user-defined types should work for user code is to be decided when recursion arrives.
* **`map` and `fold`**: `(List::map function list)` calls `function` on each element and gives the `List` of the results. `(List::fold function initial list)` calls `function` with the accumulated value and the next element, starting with `initial`, and gives the final accumulated value. `Set::fold` does the same for a `Set` (in order), and `Map::fold` for a `Map` (in key order), whose function takes the accumulated value, the key, and the value. The function argument must be the name of a function (user-defined, a host function, one of the operators such as `+`, or a built-in function on collections), resolved and type-checked statically. `and` and `or` evaluate both of their arguments when `map` or `fold` call them, because both are already at hand. It is part of the AST node rather than a subtree, so no function value ever exists at runtime, and the VM runs the loop with direct calls. In GP, whitelists (§3.6) apply to the named function, and mutation may only replace it with one of the same signature.
  ```lisp
  (function square ((x Float64)) Float64 (* x x))
  (function sum-of-squares ((values (List Float64))) Float64
    (List::fold + 0.0f64 (List::map square values)))
  ```

The genetic programming engine builds `AstBuffer`s directly and skips both text stages.

### 3.8 Initial Environment

The first usable version of Carbide is deliberately minimal. It can evaluate expressions (including `let`, `if`, and exhaustive `match`) and define functions, new-types, structs, and enums over the primitive types, through `carbide check` and `carbide run` (§7).

Collections (below) and host functions (§6.3) are available. Gas and genetic programming come later.

**Collections are built-in types, not user-defined generics.** `List`, `Map`, `Set`, and `Option` are type constructors that the checker knows, and their operations are built-in functions that work across element types, each on one kind of collection (§3.7). Because users cannot declare generic types, no type parameter ever appears in a program: every instantiation is a ground type. There is one sequence type, `List`, a persistent balanced tree. A linked list that supports taking apart a list by pattern is only useful with recursion and can be reconsidered then. Until then a type cannot contain itself even through a collection, so `(struct Node (children (List Node)))` is an error and trees cannot be defined. Anonymous tuples are not part of the language yet: structs cover returning several values, and the functions given to `Map::fold` receive the key and the value as two arguments.

**Built-in names.** The operators, `sqrt`, `not`, `list`, and `empty`, and the types `List`, `Map`, `Set`, and `Option`, are already defined, so a program that defines one of them again is rejected, like any other name that is defined twice. Generated programs, such as those of genetic programming, must avoid all of these when they name functions. The functions on collections are qualified, so names such as `size`, `insert`, and `map` are free.

**Floats as keys.** Map keys and set elements order floats by IEEE 754 `totalOrder`, except that all `NaN`s are one key, after every other float, because a program cannot tell them apart. There is only one zero (§3.7). A `NaN` is therefore equal to itself as a key, although `(== Float64_NAN Float64_NAN)` is false.

### 3.9 Deliberately Excluded (For Now)

* Macros, `eval`, and `quote`.
* Recursion (planned for later, §3.7).
* `lambda`, closures, and function-typed values.
* User-defined generics and tuples (see §3.8).
* Refinement types such as non-zero or non-negative numbers.
* A REPL, and with it incremental or repeated definition of names.
* Effectful host functions (§6.3).

---

## 4. Memory Layout: Arena AST (`Vec<AstNode>`)

Instead of recursive heap pointers (`Box<Node>`), a candidate Carbide program is stored in a **contiguous vector arena**:

```rust
pub struct AstBuffer {
    tree: Tree<AstNode>, // In post-order: children come before their parents, so the root is the last node
}

pub struct AstNode {
    type_id: TypeId, // Self-typed for O(1) crossover matching
    kind: NodeKind,  // Literal, Variable, Call, Match, ...
}
```

The flat layout is not specific to the AST: **`carbide_tree`** provides it for any node type, and the syntax trees of `carbide_parser` use it too. It also has a `Forest<Item>`, any number of such trees one after the other, which `carbide_parser` uses for the top-level forms of a source text. Its `Tree<Item>` stores, next to each item, a `ChildCount` (how many of the nodes just before it are its children) and a `SubtreeSize` (the subtree is the run of that many nodes that ends at the node). A node stores no child handles. Because the nodes are in post-order, a node's last child is the node just before it, and each earlier child is the node just before the subtree of the child after it, so the children are found by walking back with `subtree_size`.

An `AstBuilder` is given `NodeSpec`s (a type, a kind, and a child count) in post-order, and `finish` is the only place that turns them into a buffer. It hands them to a `TreeBuilder`, which checks that they form exactly one tree, and fills in the subtree sizes. So an `AstBuffer` is always a tree, with no cycles, no shared nodes, no dangling references, and no nodes that are not part of the tree. The size of a tree is bounded by a configurable **`NodeLimit`**, `u32::MAX` unless chosen otherwise (`AstBuilder::with_limit`, `DefinitionTree::parse_within`). The bodies of a checked module have the limit that their source was parsed within. The nodes of the patterns in a buffer count towards its limit too. A tree that would exceed its limit is an error, never a panic, and every buffer made from a limited buffer by extracting or replacing a subtree keeps its limit, so a genetic program can bound how large a candidate grows. The buffer has no depth limit: it is a flat vector, so dropping, cloning, comparing, and printing it never recurse, and passes over it are loops over the nodes (children come first, so a bottom-up pass is a forward loop).

Code outside the crate reaches a node only through a `NodeRef`, which borrows its buffer, so it cannot outlive the buffer, and a buffer refuses a `NodeRef` that belongs to another buffer. Extracting or replacing a subtree takes `&self` and returns a new buffer, built through the same validation, so an error or a later edit never leaves a reference dangling or the original changed.

### Benefits for Genetic Programming:
1. **Cache-Coherent Memory**: Scanning nodes in a candidate tree hits contiguous L1/L2 CPU cache lines.
2. **Cheap Crossover & Cloning**: Cloning a candidate tree is a single vector copy, and a subtree is a contiguous slice, so extracting or replacing one is a slice copy plus one linear validation pass.
3. **Handles That Cannot Go Stale**: A `NodeRef` borrows its buffer, and edits return a new buffer, so a handle can never refer to a node that an edit has moved or removed.

---

## 5. Genetic Programming Engine

### 5.1 Type-Safe Subtree Crossover ($O(1)$ Matching)
To perform crossover between Parent A and Parent B:
1. Select a random target node $N_A$ in Parent A with type `T = N_A.type_id`.
2. Filter Parent B's nodes for all candidate subtrees where `node.type_id == T`.
3. Swap the subtrees at $N_A$ and $N_B$. Because `node_a.type_id == node_b.type_id`, the resulting offspring tree is **100% syntactically and semantically valid**.

```mermaid
flowchart TD
    subgraph Parent A
        NA["Subtree A (type_id = TypeId(1) [Float64])"]
    end
    subgraph Parent B
        NB["Subtree B (type_id = TypeId(1) [Float64])"]
    end
    
    NA <-->|O(1) TypeId Swap| NB
```

### 5.2 Type-Safe Subtree Mutation
To mutate a node $N$ in Tree A:
1. Identify $T = N.\text{type\_id}$.
2. Generate a random valid Carbide AST expression evaluating to $T$.
3. Replace node $N$ with the generated subtree.

### 5.3 Ephemeral Random Constants (ERCs) & Gaussian Mutation
In addition to subtree replacement, `carbide_gp` supports **Ephemeral Random Constants (ERCs)**:
- **Generation**: Floating-point and integer literal nodes are seeded with random values sampled from configured domain ranges.
- **Gaussian Perturbance Mutation**: A float literal node $N$ can mutate by adding Gaussian noise: $v' = v + \mathcal{N}(0, \sigma^2)$, allowing fine-grained numerical optimization during evolution.

### 5.4 Bloat Control & Soft Parsimony Pressure
Rather than enforcing artificial hard tree-depth caps—which might prevent finding complex valid solutions—Carbide employs **Parsimony Pressure**. Candidate programs are allowed to grow to arbitrary depths, but their fitness incorporates a soft complexity penalty proportional to total node count:

$$\text{ParsimonyPenalty} = \lambda \times \text{node\_count}(\text{AST})$$
$$\text{AdjustedFitness} = \text{RawFitness} - \text{ParsimonyPenalty}$$

Because every VM instruction already consumes step gas (`gas_remaining -= 1`), actual execution time is inherently bounded by the VM. Simple uniform node counting provides clean parsimony pressure without requiring complex per-node weight tuning.

### 5.4.1 How `carbide_gp` Keeps Offspring Valid
* **Vocabulary**: a `Vocabulary` holds the parameters of the candidate, the allowed operators and terminals (`allow_operators`, `allow_terminals`), whether conditionals and ephemeral constants may appear, and nothing else. Its `Grammar` derives, per type, the productions that build it (operators typed as the checker types them, terminals, constants, `if`), and the height of the smallest tree for each type, so generation can always finish within a height budget or report `CannotGenerate`.
* **Generation** (`Generator`): `Full` and `Grow` trees and a ramped half-and-half seed population. Generated trees use variables, constants, operators, `if`, and, for the types given to `Vocabulary::with_types`, constructions: structs, every enum variant, new-types, `Option`s, empty collections, and struct field access. They contain no `let` or `match`. `Vocabulary::with_functions_of` adds calls of the module's host functions and of the functions defined before the target, which are the ones that the target can call.
* **Scope**: a subtree may use `let` and `match` variables, so moving one is only valid where each of its free variables is visible with the same type. Crossover swaps two subtrees and requires the free variables of both to be visible at both places (`Scope`, computed by walking from the root). Mutation generates new subtrees from every variable that is visible at the target and not hidden by another of the same name, the candidate's own `let` and pattern variables included, besides the allowed parameters.
* **Crossover and mutation** find the nodes of one type with one scan of the tree. If the chosen place has no compatible partner, another place is tried; `NoCompatibleSubtrees` and `NoReplaceableSubtree` are returned only when none has.
* **Randomness** comes from a seeded `RandomSource` (`rand`'s `StdRng`), so a run can be repeated with the same version of `rand`.

### 5.5 AST Simplification Engine (Standard & User-Defined Rules)
To eliminate redundant expressions, optimize VM instruction count, and produce clean champion `.cb` code, `carbide_ast` incorporates a deterministic **AST Simplification Engine**.

#### Standard Simplification Rules
Built-in algebraic reduction rules automatically contract standard identities:

| Category | S-Expression Pattern | Simplified Reduction |
| :--- | :--- | :--- |
| **Additive Identity** | `(+ 0 $e)` or `(+ $e 0)` | `$e` |
| **Multiplicative Identity** | `(* 1 $e)` or `(* $e 1)` | `$e` |
| **Multiplicative Zero** | `(* 0 $e)` or `(* $e 0)` | `0` |
| **Boolean Identity** | `(and $e true)` or `(and true $e)` | `$e` |
| **Boolean Absorption** | `(and $e false)` or `(or $e true)` | `false` / `true` |
| **Self-Sub/Comparison** | `(- $e $e)` or `(== $e $e)` | `0` / `true` |
| **Branch Elimination** | `(if true $then $else)` / `(if false $then $else)` | `$then` / `$else` |
| **Constant Folding** | `(+ 2.0f64 3.0f64)` | `5.0f64` |

Simplification serves genetic programming and keeps the *logical* meaning of an expression, not its exact behaviour. A rule such as `(* 0 $e) -> 0` means "don't bother evaluating `$e`", even if `$e` could fail. Floats count as the numbers they stand for, so the quirks of floating-point arithmetic are ignored: `(- $e $e)` is `0` and `(== $e $e)` is `true` even when `$e` is an infinity or `NaN`, `(* $e 0)` is `0` whatever `$e` is, and `-0.0` and `0.0` are the same number, both in constant folding and when two subexpressions are compared. Only constant folding is exact: it gives the result that running the expression would, and leaves alone a call that would fail.

Simplification is one bottom-up pass. A node is reduced as long as a rule applies to it, and the nodes that a rule builds are reduced at once, so the pass leaves nothing reducible.

**To consider later**: A fallibility analysis, inferring which expressions and functions can fail, would let simplification preserve errors where that matters.

#### User-Defined Domain Simplification Rules
Users can declare domain-specific rewrite rules in their domain specification (`library.cb`) or via the Rust API:

```lisp
# library.cb - Custom Domain Simplification Rules
(rule (distance $p $p) 0.0f64)                  # Distance to self is 0
(rule (vector-len (vector-zero)) 0.0f64)        # Length of zero vector is 0
```

#### Static Rule Validation (`size(replacement) < size(target)`)
To guarantee $O(N)$ termination and zero wasted CPU passes during simplification:
- **Static Invariant**: When domain specifications (`library.cb`) or API rules are registered, `SimplificationRule::new` (in `carbide_ast`) verifies that every user-defined rule satisfies $\text{node\_count}(\text{replacement}) < \text{node\_count}(\text{target})$.
- **Domain Load Error**: Any user rule that would not shrink the AST ($\text{node\_count}(\text{replacement}) \ge \text{node\_count}(\text{target})$) is rejected at domain initialization time with a clear error message. This prevents infinite rewrite loops and ensures rapid simplification passes.
- **Copies**: A metavariable may occur in the replacement at most as often as in the pattern. Together with the node count limit this means an instantiated replacement is never bigger than the expression it replaces.
- **Equal sizes**: Rules that keep the size, such as commuting operands, are rejected for now; they can undo each other and would need a built-in canonical ordering instead.


### 5.6 Binary Serialization for Disk Spilling
If population sizes exceed RAM limits, candidate ASTs are serialized using **`bincode`** zero-copy binary format rather than formatted to text S-expressions. Binary loading is **50x faster** than text parsing.

### 5.7 Champion Export (`AstFormatter`)
When GP completes, any evolved AST can be converted to human-readable `.cb` source code via `AstFormatter::to_cb_source(&ast)`:


```lisp
# Sample Exported Champion S-Expression (champion.cb)
(function ai-control-step ((distance Float64) (health Float64)) Command
  (if (< health 20.0f64)
      (Command::Retreat)
      (if (< distance 5.0f64)
          (Command::Attack 100i32)
          (Command::Advance))))
```

---

## 6. Execution Engine & VM Architecture

### 6.1 Linear AST $\rightarrow$ Bytecode Emission
Compiling an AST to bytecode is linear in its size: a function compiles to at most **4 instructions per AST node and per pattern node, plus its `Return`**, except that a `map` or `fold` node takes up to 8. The compiler performs a single $O(N)$ tree walk emitting fixed 64-bit aligned VM instructions:

```rust
pub enum OpCode {
    PushConstant(ConstantIndex),             // Index into the program's constant pool
    GetLocal(LocalSlot),                     // Parameters are the first locals of a frame
    SetLocal(LocalSlot),
    TeeLocal(LocalSlot),                     // Like `SetLocal`, but leaves the value on the stack
    CallFunction(EmittedCall),               // A `FunctionIndex`: a direct O(1) index into the function table
    CallBuiltin(EmittedBuiltin),             // A `BuiltinOperation`: a built-in function and what it has to know about its operands
    BranchIfFalse(JumpOffset),               // Forward, like every jump but `JumpBack`
    Jump(JumpOffset),
    JumpUnlessVariant { variant_index: VariantIndex, offset: JumpOffset },
    MakeStruct(EmittedConstruction),         // Field count
    MakeEnum { variant_index: VariantIndex, payload_count: EmittedConstruction },
    GetField(PartIndex),                     // Field of a struct or payload value of an enum
    MakeList(EmittedConstruction),           // Element count
    CallCollection(EmittedCollection),       // A `CollectionFunction`: a built-in function on collections
    JumpIfEmpty(JumpOffset),                 // Pops a collection
    TakeFirst(LocalSlot),                    // Removes the first element of a collection in a local, and pushes it
    JumpBack(JumpOffset),                    // Repeats a loop
    Return,
    Unreachable,                             // Failure of the last arm of an exhaustive `match`
}
```

Every instruction is 64 bits, aligned to 64 bits. The operands that refer to something are types of their own, which do not hand out their numbers, so one cannot be used for another. A `VariantIndex` is 16 bits wide, so that it fits next to a jump offset. Jump offsets are relative and function indexes are program-wide, so functions are simply laid out one after the other. Local variables, pattern variables, and parameters live in numbered slots of the function's frame, which sits on the operand stack; slots are reused by scopes that do not overlap. The compiler (`Compiler::compile(module, &entry_name)`) also computes the static stack limits (§6.2) while it emits code. Like the front end, it never recurses once per level of nesting. For every instruction that can fail (integer arithmetic, `sqrt`, building a struct, enum value, or list, and adding to a collection), the `Program` records the node that it evaluates (§6.2).

A `match` compiles to a chain of tests that jump to the next arm on failure. A pattern variable names the slot that holds the part it matches, and a part is only copied to a slot if it is bound to a variable or has parts of its own to test, so a pattern node costs at most four instructions. A call of `and` or `or` compiles to branches, like an `if`; only `map` and `fold` apply them as `BuiltinOperation`s. No operation exists for an operand type that its function does not take.

`map` and `fold` compile to loops. The elements that are still to be walked are kept in a local slot, `TakeFirst` takes them from it one at a time (the key and the value of a map entry), and the function is applied with an ordinary direct call, so a loop never re-enters the interpreter. `map` builds its list on the operand stack, below the element that the function is applied to. An empty collection is a constant, an `Option` is made with `MakeEnum`, and `list` is `MakeList`.

#### Runtime Stack `Value` Representation
At the VM execution layer, data values on the operand stack are represented by `enum Value`:

```rust
#[derive(Clone, Debug)]                   // `PartialEq` for tests only: the built-in `==` compares primitives
pub enum Value {
    Void,
    Bool(bool),
    Int(i64),
    UInt(u64),
    Int128(i128),
    UInt128(u128),
    Float(FloatValue),                    // An `f64` that is never `-0.0`
    Char(char),
    String(SmolStr),
    Struct(SharedValueList),
    Enum { variant_index: VariantIndex, payload: SharedValueList },
    List(SharedList),                     // A shared `imbl::Vector<Value>`
    Map(SharedMap),                       // A shared `imbl::OrdMap<OrderedValue, Value>`
    Set(SharedSet),                       // A shared `imbl::OrdSet<OrderedValue>`
}
```
*(`SharedValueList` is a shared `Arc<[Value]>`, and an empty one needs no allocation. Values can nest as deeply as there are types, so each of these records how deeply it nests, and dropping one recurses only up to a fixed depth and continues with a loop below that. Comparing keys and printing do not recurse either.)*
*(Integers of up to 64 bits share `Int` or `UInt`, and a `Float32` is stored widened to `f64`; the instruction that operates on a value knows its width.)*
*(New-types like `Uuid`, which wraps a `String`, are stored unboxed at runtime as `Value::String`, achieving zero allocation indirection while compile-time AST checking enforces distinct `TypeId`s).*
*(`OrderedValue` wraps a `Value` and orders it as described in §3.7. An `Option` is an `Enum` whose variant 0 is `Option::None` and variant 1 is `Option::Some`.)*

### 6.2 Error Handling & Gas Step Limit

Functions always terminate (§3.7), but some operations can fail. Execution then stops with a `VmError`, which `execute` returns in an `ExecutionError` together with the `NodeLocation` of the failure: the name of the function and the position of the node in its body. A `SourceMap` (§3.7) turns that into a line and column. Looking it up costs nothing while a program runs without failing, and needs no source text to compile. A VM that returns an error has emptied its stacks, so it holds no values of the failed run.

The errors are:

* Division or modulo by zero.
* `sqrt` of a negative number.
* Integer overflow.
* A value that would hold more than the VM's `ValueLimit`, which is 2²⁴ (16,777,216) values unless `CarbideVm::with_value_limit` gives another (at most 2³² - 2), counting those nested in it: elements, fields, payload values, and the keys and values of maps. One that is held twice counts twice. Values share their parts, so joining a list to itself again and again gets there with little memory, and without a limit, comparing or printing such a value would take practically forever. At the default limit, each takes under a second.

Floats follow IEEE 754 instead, except that they have one zero (§3.7): dividing a float by zero or overflowing gives an infinity or `NaN`, not a `VmError`. Integers of every width are checked against their own width, so `127i8 + 1i8` overflows. The remainder of the minimum value by `-1` is `0` for every width, not an overflow.

```rust
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum VmError {
    #[error("Division by zero")]
    DivideByZero,
    #[error("Square root of a negative number")]
    NegativeSquareRoot,
    #[error("Integer overflow")]
    IntegerOverflow,
    #[error("A value would hold more than {0} values")]
    ValueTooLarge(ValueLimit),
    #[error("The gas limit was reached")]
    GasExhausted,
}

pub struct CarbideVm {
    stack: OperandStack,
    frames: CallStack,        // One `CallFrame` per active function call: return address and locals base
}


impl CarbideVm {
    pub fn execute(&mut self, program: &Program) -> Result<Value, ExecutionError> {
        // Empties both stacks, and allocates them to the limits of the program.
        self.prepare(program);
        // Where the locals of the running function are is kept at hand, because many instructions need it.
        let (mut instruction_pointer, mut locals_base): (InstructionAddress, FrameBase) =
            self.enter(program.entry_function(), InstructionAddress::START);
        loop {
            match program.instruction(instruction_pointer) {
                // Opcode execution logic: advances, jumps, calls or returns...
            }
        }
    }
}

```

Violated VM invariants, such as stack underflow or a value of the wrong type, are bugs in Carbide rather than program errors, so they are not `VmError` variants.

#### Static Stack Limits
Without recursion the call graph is acyclic, so the compiler computes the maximum call depth (the longest path through the graph) and the maximum operand stack size in linear time. The VM allocates both stacks to those sizes before execution, so neither can overflow or grow while running, and no call depth limit is needed.

#### Gas Limit (Introduced with Genetic Programming)
Termination is guaranteed, but running time can still be exponential in program size (e.g. a long chain of functions that each call the next one twice). Genetic programming therefore adds a **Gas Limit**: the VM counts down `gas_remaining` on every instruction and fails with `VmError::GasExhausted` at zero. The standalone environment has no gas limit.

The limit is a `Gas` value given per run (`CarbideVm::execute_with_gas`, or `execute_with_context_and_gas` for programs with host functions); `execute` runs with `Gas::UNLIMITED`. One unit is spent per instruction. `map` and `fold` are loops of instructions, so every element that they go through costs gas. `CarbideVm::gas_used` reports what the last run spent, whether it succeeded or not; the adaptive scaling below reads it.

When a candidate fails with any `VmError`, the GP harness assigns a fitness penalty and proceeds to the next candidate without crashing the host.

#### Adaptive Dynamic Gas Scaling (Median Gas Budgeting)
Rather than maintaining a static hardcoded gas limit throughout the entire evolution run, `carbide_gp` dynamically recalculates the gas limit per generation based on population performance:

$$\text{GasLimit}_{\text{gen } k+1} = \text{clamp}\left( 2.0 \times \text{MedianGas}_{\text{gen } k}, \; \text{MinGas}, \; \text{MaxGas} \right)$$

* **Why Median (not Mean)**: Candidate populations may contain extremely expensive candidates that run until they hit the gas ceiling. The **median** measures the true central tendency of functional candidates and is immune to such outliers.
* **Generous Headroom ($2.0\times$)**: Scaling by $2.0\times$ the median gas of successful candidates from generation $k$ provides generous computational headroom for offspring to evolve deeper logic in generation $k+1$.
* **Safeguard Bounds**:
  - `MinGas` (e.g. 500 steps): Prevents the limit from collapsing if early candidates evaluate simple constant expressions.
  - `MaxGas` (e.g. 100,000 steps): Hard ceiling protecting host execution.
  - `Gen 0 Seed`: Starts with an initial seed gas budget (e.g. 1,000 steps).


### 6.3 Host Rust Call Interface (Foreign Function Interface / Host API)

To enable calling native Rust code from Carbide programs (for game engine queries, math libraries, or spatial lookups), Carbide provides a dedicated Host Call Interface.

#### Pure Read-Only Host Access Philosophy
Carbide operates strictly as a **pure decision engine**. Host functions are provided **read-only access** (`&HostContext`) to host state. Carbide programs **cannot mutate host state directly**, and there are no effectful host functions. The only output is the program's result, which the caller (the CLI or an embedding host) receives and may display after execution ends.

Instead, a candidate Carbide program computes a decision and returns a structured value (e.g. `struct` or `enum` command like `AIActionResult`). The host Rust engine then inspects the returned value and applies state mutations in the game loop.

#### Benefits of Read-Only Host Context:
1. **100% Lock-Free Parallel Fitness Evaluation**: Multiple Rayon worker threads can concurrently query `&HostContext` without locks, mutexes, or data races (`Send + Sync`).
2. **Referential Transparency & Determinism**: Evaluating a candidate tree with identical inputs and `&HostContext` produces identical outputs, as long as the host functions themselves are deterministic, which is the host's responsibility.
3. **No Unintended Side-Effects**: Candidate S-expressions evolved during GP runs cannot accidentally mutate host memory or break game state invariants.

#### Host Function Registration
A host function receives a read-only reference to the host's context and a slice of the argument values. It returns a `Value` of the type that its signature states, or a `HostError`. A signature (`HostSignature`) lists the `HostType` of every argument and of the result. A `HostType` is as precise as the VM can tell values apart: it names the width of a number (`Int32` and `Int64` differ, although both are stored as `Value::Int`), and a new-type has the type that it wraps. Only primitive types, and new-types of them, can be used in a host function declaration; the checker refuses structs, enums, tuples, options, lists, maps, and sets (`UnsupportedHostType`), because the VM cannot check their contents. That can change once a signature can describe them. The host states the signature when it registers the function, and `bind` refuses a function whose signature is not the one that the program declares, so a mismatch is an error before the run. The VM also checks every result: one of the wrong variant, or a number outside the range of its width, ends the run with `VmError::HostResultMismatch` instead of confusing the instructions that use the value. Every registered function is available to every program that declares it. The context type is chosen by the host; `()` serves when there is none.

```rust
use carbide_vm::{BoundProgram, CarbideVm, HostError, HostRegistry, HostSignature, HostType, Value};

fn rust_pathfind(context: &GameContext, arguments: &[Value]) -> Result<Value, HostError> {
    let [Value::Float(x), Value::Float(y)] = arguments else {
        return Err(HostError::new("expected two floats"));
    };
    let distance: f64 = context.navmesh.query_distance(*x, *y).ok_or_else(|| HostError::new("outside the navmesh"))?;
    Ok(Value::Float(distance))
}

let mut registry: HostRegistry<GameContext> = HostRegistry::new();
let signature: HostSignature = HostSignature::new(vec![HostType::Float64, HostType::Float64], HostType::Float64);
registry.register("rust_pathfind", signature, rust_pathfind)?;
// Binding finds every host function that the program calls, so a missing one is reported before the run starts.
// The result runs this program only: the functions cannot be paired with another program by mistake.
let bound: BoundProgram<'_, GameContext> = registry.bind(&program)?;
let result: Value = CarbideVm::new().execute_with_context(&bound, &context)?;
```

`CarbideVm::execute` is the same without host functions: a program that calls one fails with `VmError::UnboundHostFunction`, which is what `carbide run` reports. A program may declare host functions that it never calls.

#### Carbide S-Expression Host Declarations
Host functions are declared in domain specification files (`library.cb`):

```lisp
# Declare native Rust function signature in domain library
(function-host rust_pathfind ((x Float64) (y Float64)) Float64)

# Call host function inside Carbide candidate expressions
(let ((cost (rust_pathfind 10.0f64 20.0f64)))
  (* cost 1.5f64))
```

#### Bytecode Integration & Execution Safety
- **Opcode**: `OpCode::CallHost(u32)` indexes into the program's host function entries, which the compiler numbers in order of first call and which hold each function's name and the signature that the program declares for it. `HostRegistry::bind` turns them into a `BoundProgram` in the same order. The arguments stay on the operand stack while the function runs and are replaced by its result.
- **Panic Safety**: Host calls wrap execution in `std::panic::catch_unwind`. A Rust panic inside a host function is caught and converted into `VmError::HostPanic` (this needs unwinding panics, and the panic hook still reports the panic first), and an `Err` of the function becomes `VmError::HostFailure`; both name the function and carry a message, and both end the run like any other `VmError`. The VM can run another program afterwards.
- **Gas Accounting** (once gas exists, §6.2): Host functions deduct a baseline gas cost upon entry, plus optional custom gas cost calculations for computationally heavy operations.
- **Thread Safety**: All host function bindings are `Send + Sync`, so a registry can be shared and Rayon can execute population evaluations concurrently across CPU cores. The context must be `Sync` to be shared the same way; the VM itself does not require it.



---

## 7. Standalone Environment

The `carbide` CLI runs programs without any embedding host or genetic programming run:

* **`carbide check <file.cb>`**: Parses and type-checks a program, reporting errors with source locations.
* **`carbide run <file.cb>`**: Checks and compiles the program, executes its zero-parameter `main` function, and prints the result.

A standalone program consists of `new-type`, `struct`, `enum`, `function`, and `function-host` definitions. No host provides the host functions, so a program that calls one fails with a runtime error. It needs no `function-target`, which only GP domain specifications require. The named return type rule for `main` (§3.5) applies.

**Result printing** happens after execution ends and uses Carbide literal and constructor syntax, so what is printed can be read back as an expression: `(Point 1.0f64 2.0f64)`, `(Shape::Circle 1.5f64)`, `Shape::Dot`, `(Distance (Meters 3.0f64))`. The printer (`ValuePrinter` in `carbide_vm`) is driven by the return type's `TypeId`, because runtime values alone carry neither type names nor variant names, and new-types are unboxed. Like the compiler, it never recurses once per level of nesting. The result is written as it is printed, not gathered first, because the text of a value that shares its parts can be far larger than the value itself.

**Errors** are written to standard error as `file.cb:line:column: error: message`, followed by the line with the region underlined; of a long line, only a part around the start of the region is shown, and of a long message, which can quote source text, only the start and the end. A compile error, such as a missing `main`, has no location. A program file that cannot be read, or output that cannot be written, is reported as `carbide: cannot …`; a reader of the output that went away is not reported. **Runtime errors** (§6.2) are reported by `carbide run`, at the node that failed. There is no gas limit.

Unprintable characters, meaning control characters, line and paragraph separators, interlinear annotation characters, and the invisible characters with Unicode's `Default_Ignorable_Code_Point` property (from `icu_properties`), such as text direction overrides and fillers, are shown as escapes wherever a message holds text of the user's (source text and paths), so that none of it reaches the terminal as it is. The zero-width joiners (§3.1) and variation selectors are left alone. The same characters are escaped in printed `Char` and `String` results.

`carbide` exits with 0 on success, 1 if the program cannot be read, checked, or run, or the output cannot be written, and 2 if the command line is wrong. These hold even when standard error cannot be written. The command line is parsed with `clap`, which provides `-h`/`--help`, `help [command]`, and `-V`/`--version`; its usage errors are shown as `clap` writes them, arguments included.

---

## 8. Persistent Data Structures & Structural Sharing

Built-in collections feature **structural sharing** via Rust's persistent data structures (`imbl` crate):

| Container Type | Internal Implementation | Complexity | Structural Sharing |
| :--- | :--- | :--- | :--- |
| **`List[T]`** | Relaxed Radix Balanced Tree (`imbl::Vector<T>`) | `append`, `prepend`, `get`: $O(\log N)$ | Shared tree nodes for unmodified subtrees. |
| **`Map[K, V]`** | Balanced B-tree (`imbl::OrdMap<K, V>`) | `insert`, `get`, `remove`: $O(\log N)$ | Shared tree nodes for unmodified subtrees. |
| **`Set[T]`** | Balanced B-tree (`imbl::OrdSet<T>`) | `insert`, `contains`, `remove`: $O(\log N)$ | Shared tree nodes for unmodified subtrees. |

Maps and sets are trees rather than hash tables because iteration order must be deterministic, and because every value has a total order (§3.7) but not every value has a stable hash.

## 9. Multithreading & Parallel Fitness Evaluation

Candidate evaluations during GP runs are **embarrassingly parallel**. Candidate #1 and Candidate #10,000 are completely independent.

### Lock-Free Read-Only `HostContext` & Rayon Worker Thread Pooling
Rayon distributes evaluation tasks across OS worker threads (matching hardware CPU cores). Because `HostContext` access is strictly **read-only**, thousands of parallel candidate tasks can concurrently read `&HostContext` without locks or contention.

To eliminate heap allocation thrashing during evaluation loops, each OS worker thread initializes its own reusable `CarbideVm` instance using Rayon's `par_iter().map_init()`:

```rust
use rayon::prelude::*;

pub fn evaluate_population(
    population: &[Module],
    entry_name: &FunctionName,
    host_context: &HostContext,
    max_gas: Gas,
) -> Vec<f64> {
    population
        .par_iter()
        .map_init(
            CarbideVm::new, // One VM stack allocation per Rayon worker thread
            |vm: &mut CarbideVm, candidate: &Module| {
                let program: Program = Compiler::compile(candidate, entry_name)
                    .expect("every candidate has the entry function, without parameters");
                match vm.execute_with_context_and_gas(&program, host_context, max_gas) {
                    Ok(result_value) => host_context.compute_fitness(result_value),
                    // Fitness penalty for a failed run, such as one of excessive cost.
                    Err(_) => 0.0,
                }
            },
        )
        .collect()
}
```

The compiler takes a `Module`, which only the checker can make (§3.7), while the genetic programming engine builds `AstBuffer`s. How an evolved candidate becomes part of a `Module` is still to be decided.


---

## 10. Project Directory & Module Layout

The `carbide` workspace is organized into clean, specialized Rust crates:

```text
carbide/
├── Cargo.toml                  # Workspace root manifest
├── devenv.nix                  # Nix/Devenv environment configuration
├── devenv.yaml                 # Devenv inputs
├── rust-toolchain.toml         # Rust stable toolchain configuration
├── DESIGN.md                   # This architecture document
├── crates/
│   ├── carbide_types/          # TypeRegistry, TypeId, primitives, literals, built-ins, spans, SourceMap
│   ├── carbide_tree/           # Flat post-order Tree/Forest, TreeBuilder, NodeLimit
│   ├── carbide_ast/            # AstBuffer, AstNode arena, AstFormatter pretty-printer
│   ├── carbide_parser/         # S-expression lexer & parser (# comments, literals)
│   ├── carbide_checker/        # Name resolution, type checking, Module construction
│   ├── carbide_compiler/       # Linear AST -> Bytecode emitter
│   ├── carbide_vm/             # Indexed Bytecode VM engine
│   ├── carbide_gp/             # STGP Crossover, Mutation, Rayon fitness evaluator
│   └── carbide_cli/            # `carbide` command-line interface
└── benches/                    # Criterion benchmarks (Lexer, Compiler, VM MIPS, Rayon)
```

`carbide_vm` depends on no crate of the front end (`carbide_parser`, `carbide_ast`, `carbide_checker`, `carbide_compiler`), so that a host can ship precompiled bytecode and the VM alone. What both sides need is in `carbide_types` and `carbide_tree`, which is where `NodePosition` is, so that only a tree hands one out.

---

## 11. Name & Branding Rationale

### Why "Carbide"?
Originally conceived during early exploration of Scheme/Lisp architectures (referencing *Steel*), **Carbide** has evolved into a completely independent language and VM designed specifically for Strongly Typed Genetic Programming and high-speed Game AI.

The name **Carbide** is an excellent fit for the project:
1. **Extreme Hardness & Precision**: Carbide (e.g. Tungsten Carbide) is an ultra-hard industrial compound used for high-speed cutting tools and precision manufacturing. This reflects Carbide's strict static type safety (zero runtime type errors during GP runs) and hardened AST memory layouts.
2. **High Speed Execution**: Carbide tools are engineered to operate under intense thermal and mechanical stress without degrading. Similarly, the Carbide VM is built for zero GC pauses, linear-time compilation, and high-frequency game engine ticks.
3. **Short & Distinctive**: Concise `.cb` file extension, clean crate naming (`carbide_vm`, `carbide_types`, etc.), and strong identity separate from existing scripting engines.

