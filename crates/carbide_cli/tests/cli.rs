//! End-to-end tests of the `carbide` binary.

use std::collections::BTreeSet;
use std::ffi::OsStr;
#[cfg(target_os = "linux")]
use std::fs::File;
use std::fs::{create_dir_all, write};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::Mutex;

#[derive(Debug, PartialEq, Eq)]
struct Outcome {
    exit_code: i32,
    stdout: String,
    stderr: String,
}

impl Outcome {
    fn success(stdout: &str) -> Self {
        Self {
            exit_code: 0,
            stdout: stdout.to_owned(),
            stderr: String::new(),
        }
    }

    fn failure(stderr: &str) -> Self {
        Self {
            exit_code: 1,
            stdout: String::new(),
            stderr: stderr.to_owned(),
        }
    }
}

impl From<Output> for Outcome {
    fn from(output: Output) -> Self {
        Self {
            exit_code: output.status.code().unwrap(),
            stdout: String::from_utf8(output.stdout).unwrap(),
            stderr: String::from_utf8(output.stderr).unwrap(),
        }
    }
}

/// The `carbide` binary under test.
struct Carbide;

impl Carbide {
    fn command() -> Command {
        Command::new(env!("CARGO_BIN_EXE_carbide"))
    }

    fn outcome(arguments: &[&str]) -> Outcome {
        Self::command().args(arguments).output().unwrap().into()
    }

    /// Writes `source` to `program.cb` in a directory of its own, and runs `carbide <subcommand> program.cb` there.
    fn outcome_on(subcommand: &str, test_name: &str, source: &str) -> Outcome {
        Self::command()
            .args([subcommand, "program.cb"])
            .current_dir(TestDirectory::with_program(test_name, source).0)
            .output()
            .unwrap()
            .into()
    }

    fn assert_run(test_name: &str, source: &str, expected_output: &str) {
        let outcome: Outcome = Self::outcome_on("run", test_name, source);
        assert_eq!(outcome, Outcome::success(&format!("{expected_output}\n")), "{source}");
    }
}

/// A directory that only one test uses.
struct TestDirectory(PathBuf);

impl TestDirectory {
    /// The directory of `test_name`. Tests run in parallel, so no two of them may use one name.
    fn new(test_name: &str) -> Self {
        static CLAIMED_NAMES: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
        let unclaimed: bool = CLAIMED_NAMES.lock().unwrap().insert(test_name.to_owned());
        assert!(unclaimed, "two tests use the directory `{test_name}`");
        let directory: PathBuf = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(test_name);
        create_dir_all(&directory).unwrap();
        Self(directory)
    }

    /// The directory of `test_name`, with `source` written to `program.cb` in it.
    fn with_program(test_name: &str, source: &str) -> Self {
        let directory: Self = Self::new(test_name);
        write(directory.0.join("program.cb"), source).unwrap();
        directory
    }
}

#[test]
fn test_run_prints_primitives() {
    let cases: [(&str, &str, &str); 8] = [
        ("void", "Void", "()"),
        ("bool", "Bool", "true"),
        ("integer", "Int128", "-170141183460469231731687303715884105728i128"),
        ("word", "Word8", "255u8"),
        ("float32", "Float32", "0.1f32"),
        ("float64", "Float64", "1e-7f64"),
        ("char", "Char", "'\\n'"),
        ("string", "String", "\"a \\\"b\\\" \\u{1b}\\u{202e}\""),
    ];
    for (test_name, return_type, literal) in cases {
        Carbide::assert_run(
            test_name,
            &format!("(function main () {return_type} {literal})"),
            literal,
        );
    }
}

#[test]
fn test_run_prints_floats_without_digits_as_they_can_be_written() {
    for (index, literal) in ["Float64_INFINITY", "-Float64_INFINITY", "Float64_NAN"]
        .into_iter()
        .enumerate()
    {
        Carbide::assert_run(
            &format!("non_finite_{index}"),
            &format!("(function main () Float64 {literal})"),
            literal,
        );
    }
    Carbide::assert_run(
        "computed_infinity",
        "(function main () Float32 (/ -1.0f32 0.0f32))",
        "-Float32_INFINITY",
    );
}

#[test]
fn test_run_prints_values_of_the_types_of_the_program() {
    let types: &str = "(struct Nothing)
(struct Point (x Float64) (y Float64))
(enum Shape (Circle Point Float64) (Dot))
(new-type Meters Float64)
(new-type Distance Meters)";
    let cases: [(&str, &str, &str); 5] = [
        ("empty_struct", "Nothing", "(Nothing)"),
        ("struct", "Point", "(Point 1.0f64 2.5f64)"),
        (
            "variant_with_payload",
            "Shape",
            "(Shape::Circle (Point 0.0f64 0.0f64) 2.0f64)",
        ),
        ("variant_without_payload", "Shape", "Shape::Dot"),
        ("new_type", "Distance", "(Distance (Meters 3.0f64))"),
    ];
    for (test_name, return_type, value) in cases {
        Carbide::assert_run(
            test_name,
            &format!("{types}\n(function main () {return_type} {value})"),
            value,
        );
    }
}

#[test]
fn test_run_evaluates_calls_and_matches() {
    Carbide::assert_run(
        "calls",
        "# The area of a square.
(enum Shape (Circle Float64) (Square Float64))
(function area ((shape Shape)) Float64
  (match shape
    ((Shape::Circle radius) (* 3.0f64 (* radius radius)))
    ((Shape::Square side) (* side side))))
(function main () Float64 (let ((shape (Shape::Square 3.0f64))) (area shape)))",
        "9.0f64",
    );
}

#[test]
fn test_check_succeeds_silently_without_main() {
    let outcome: Outcome = Carbide::outcome_on("check", "check_without_main", "(function other () Int32 1i32)");
    assert_eq!(outcome, Outcome::success(""));
}

#[test]
fn test_check_does_not_run_the_program() {
    let outcome: Outcome = Carbide::outcome_on("check", "check_no_run", "(function main () Int32 (/ 1i32 0i32))");
    assert_eq!(outcome, Outcome::success(""));
}

#[test]
fn test_parse_error() {
    let outcome: Outcome = Carbide::outcome_on("run", "parse_error", "(function main () Int32\n  (+ 1i32 2i32)))");
    assert_eq!(
        outcome,
        Outcome::failure("program.cb:2:17: error: Unexpected `)`\n  |\n2 |   (+ 1i32 2i32)))\n  |                 ^\n")
    );
}

#[test]
fn test_type_error() {
    let expected: Outcome =
        Outcome::failure("program.cb:2:3: error: Expected type `Int32`, found `Bool`\n  |\n2 |   true)\n  |   ^^^^\n");
    for subcommand in ["check", "run"] {
        let test_name: String = format!("type_error_{subcommand}");
        let outcome: Outcome = Carbide::outcome_on(subcommand, &test_name, "(function main () Int32\n  true)");
        assert_eq!(outcome, expected);
    }
}

#[test]
fn test_compile_errors() {
    let missing: Outcome = Carbide::outcome_on("run", "no_main", "(function other () Int32 1i32)");
    assert_eq!(
        missing,
        Outcome::failure("program.cb: error: The program has no function `main` to run\n")
    );
    let parameters: Outcome = Carbide::outcome_on("run", "main_parameters", "(function main ((a Int32)) Int32 a)");
    assert_eq!(
        parameters,
        Outcome::failure("program.cb: error: The function `main` cannot be run, because it takes parameters (1)\n")
    );
}

#[test]
fn test_runtime_errors_are_located_in_the_function_that_failed() {
    let cases: [(&str, &str, &str, &str); 3] = [
        ("divide", "Int32", "(/ 1i32 0i32)", "Division by zero"),
        ("overflow", "Int32", "(+ 2147483647i32 1i32)", "Integer overflow"),
        (
            "square_root",
            "Float64",
            "(sqrt -1.0f64)",
            "Square root of a negative number",
        ),
    ];
    for (test_name, return_type, body, message) in cases {
        let source: String =
            format!("(function fail () {return_type}\n  {body})\n(function main () {return_type} (fail))");
        let carets: String = "^".repeat(body.len());
        let expected: Outcome = Outcome::failure(&format!(
            "program.cb:2:3: error: runtime error: {message} in function `fail`\n  |\n2 |   {body})\n  |   {carets}\n"
        ));
        assert_eq!(Carbide::outcome_on("run", test_name, &source), expected);
    }
}

#[test]
fn test_control_characters_in_the_source_do_not_reach_the_terminal() {
    let outcome: Outcome = Carbide::outcome_on("check", "escaping", "(function main () String \"\\\u{1b}\")");
    // The backslash is that of the source, and what follows it stands for the control character.
    let expected: &str = r#"program.cb:1:26: error: Invalid escape sequence `\\u{1b}`
  |
1 | (function main () String "\\u{1b}")
  |                          ^^^^^^^^
"#;
    assert_eq!(outcome, Outcome::failure(expected));
}

#[test]
fn test_unreadable_file() {
    let outcome: Outcome = Carbide::outcome(&["run", "no\u{1b}such.cb"]);
    assert_eq!(outcome.exit_code, 1);
    assert_eq!(outcome.stdout, "");
    assert!(outcome.stderr.starts_with("carbide: cannot read `no\\u{1b}such.cb`: "));
}

#[test]
fn test_usage_errors() {
    let cases: [(&[&str], &str); 5] = [
        (&[], "Usage: carbide <COMMAND>"),
        (&["build", "a.cb"], "unrecognized subcommand 'build'"),
        (&["run"], "<PROGRAM_PATH>"),
        (&["check", "a.cb", "b.cb"], "unexpected argument 'b.cb'"),
        (&["run", "--fast", "a.cb"], "unexpected argument '--fast'"),
    ];
    for (arguments, message) in cases {
        let outcome: Outcome = Carbide::outcome(arguments);
        assert_eq!(outcome.exit_code, 2, "{arguments:?}");
        assert_eq!(outcome.stdout, "");
        assert!(outcome.stderr.contains(message), "{}", outcome.stderr);
    }
}

#[test]
fn test_help() {
    let cases: [(&[&str], &str); 4] = [
        (&["-h"], "Usage: carbide <COMMAND>"),
        (&["--help"], "Usage: carbide <COMMAND>"),
        (&["help"], "Usage: carbide <COMMAND>"),
        (&["help", "run"], "Usage: carbide run <PROGRAM_PATH>"),
    ];
    for (arguments, usage) in cases {
        let outcome: Outcome = Carbide::outcome(arguments);
        assert_eq!(outcome.exit_code, 0, "{arguments:?}");
        assert_eq!(outcome.stderr, "");
        assert!(outcome.stdout.contains(usage), "{}", outcome.stdout);
    }
}

#[test]
fn test_version() {
    let expected: Outcome = Outcome::success(concat!("carbide ", env!("CARGO_PKG_VERSION"), "\n"));
    for arguments in [["-V"], ["--version"]] {
        assert_eq!(Carbide::outcome(&arguments), expected);
    }
}

#[cfg(target_os = "linux")]
#[test]
fn test_a_path_need_not_be_unicode() {
    use std::os::unix::ffi::OsStrExt;
    let directory: PathBuf = TestDirectory::new("non_unicode_path").0;
    let file_name: &OsStr = OsStr::from_bytes(b"bad\xff.cb");
    write(directory.join(file_name), "(function main () Int32 1i32)").unwrap();
    let output: Output = Carbide::command()
        .arg(OsStr::new("run"))
        .arg(file_name)
        .current_dir(directory)
        .output()
        .unwrap();
    assert_eq!(Outcome::from(output), Outcome::success("1i32\n"));
}

/// A stream that every write to fails, because the device is full.
#[cfg(target_os = "linux")]
struct FullDevice;

#[cfg(target_os = "linux")]
impl FullDevice {
    fn stream() -> Stdio {
        File::create("/dev/full").unwrap().into()
    }
}

#[cfg(target_os = "linux")]
#[test]
fn test_a_failure_to_write_the_output_is_reported() {
    let directory: PathBuf = TestDirectory::with_program("full_disk", "(function main () Int32 1i32)").0;
    let cases: [(&[&str], &str); 2] = [(&["run", "program.cb"], "result"), (&["--version"], "output")];
    for (arguments, output_name) in cases {
        let output: Output = Carbide::command()
            .args(arguments)
            .current_dir(&directory)
            .stdout(FullDevice::stream())
            .output()
            .unwrap();
        let outcome: Outcome = output.into();
        assert_eq!(outcome.exit_code, 1);
        let message: String = format!("carbide: cannot write the {output_name}: ");
        assert!(outcome.stderr.starts_with(&message), "{}", outcome.stderr);
    }
}

#[cfg(target_os = "linux")]
#[test]
fn test_the_exit_code_holds_when_standard_error_cannot_be_written() {
    let directory: PathBuf = TestDirectory::with_program("full_standard_error", "(function main () Int32 true)").0;
    let cases: [(&[&str], i32); 3] = [
        (&["check", "program.cb"], 1),
        (&["check", "missing.cb"], 1),
        (&["build"], 2),
    ];
    for (arguments, exit_code) in cases {
        let output: Output = Carbide::command()
            .args(arguments)
            .current_dir(&directory)
            .stderr(FullDevice::stream())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(exit_code), "{arguments:?}");
    }
}

#[test]
fn test_run_prints_each_kind_of_collection_and_option() {
    for (number, (return_type, body, printed)) in [
        ("(List Int32)", "(list 1i32 2i32)", "(list 1i32 2i32)"),
        ("(List Int32)", "(empty (List Int32))", "(empty (List Int32))"),
        ("(Set Char)", "(empty (Set Char))", "(empty (Set Char))"),
        (
            "(Set Char)",
            "(Set::insert (Set::insert (empty (Set Char)) 'b') 'a')",
            "(Set::insert (Set::insert (empty (Set Char)) 'a') 'b')",
        ),
        (
            "(Map Int32 (List Bool))",
            "(Map::insert (Map::insert (empty (Map Int32 (List Bool))) 2i32 (list true)) 1i32 (empty (List Bool)))",
            "(Map::insert (Map::insert (empty (Map Int32 (List Bool))) 1i32 (empty (List Bool))) 2i32 (list true))",
        ),
        ("(Option Int32)", "(Option::Some 1i32)", "(Option::Some 1i32)"),
        (
            "(Option (Option (Set Char)))",
            "(Option::Some (Option::None (Set Char)))",
            "(Option::Some (Option::None (Set Char)))",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let test_name: String = format!("collection_{number}");
        Carbide::assert_run(&test_name, &format!("(function main () {return_type} {body})"), printed);
        // What is printed is an expression for the same value.
        Carbide::assert_run(
            &format!("{test_name}_again"),
            &format!("(function main () {return_type} {printed})"),
            printed,
        );
    }
}

#[test]
fn test_run_uses_a_list() {
    Carbide::assert_run(
        "sum_of_squares",
        "(function square ((x Float64)) Float64 (* x x))
         (function sum-of-squares ((xs (List Float64))) Float64 (List::fold + 0.0f64 (List::map square xs)))
         (function main () Float64 (sum-of-squares (list 1.0f64 2.0f64 3.0f64)))",
        "14.0f64",
    );
    Carbide::assert_run(
        "list_functions",
        "(function negate ((x Int32)) Int32 (- 0i32 x))
         (struct Summary (size Word64) (first (Option Int32)) (last (Option Int32)) (second (Option Int32))
                         (beyond (Option Int32)) (all (List Int32)) (none (List Int32)))
         (function main () Summary
           (let ((xs (List::concat (List::prepend (List::append (list 2i32) 3i32) 1i32) (list 4i32))))
             (Summary (List::size xs) (List::first xs) (List::last xs) (List::get xs 1u64) (List::get xs 4u64)
                      xs (List::map negate (empty (List Int32))))))",
        "(Summary 4u64 (Option::Some 1i32) (Option::Some 4i32) (Option::Some 2i32) (Option::None Int32) \
         (list 1i32 2i32 3i32 4i32) (empty (List Int32)))",
    );
}

#[test]
fn test_run_uses_a_map() {
    Carbide::assert_run(
        "map_lookup",
        "(function price ((prices (Map String Word64)) (name String)) Word64
           (match (Map::get prices name)
             ((Option::Some found) found)
             ((Option::None) 0u64)))
         (function add-entry ((sum Word64) (name String) (value Word64)) Word64 (+ sum value))
         (function main () (List Word64)
           (let ((empty-prices (empty (Map String Word64))))
             (let ((prices (Map::insert (Map::insert (Map::insert empty-prices \"pear\" 3u64) \"apple\" 2u64) \"fig\" 9u64)))
               (let ((fewer (Map::remove prices \"fig\")))
                 (list (Map::size prices) (Map::size fewer) (price prices \"fig\") (price fewer \"fig\")
                       (Map::fold add-entry 0u64 prices) (Map::size empty-prices))))))",
        "(list 3u64 2u64 9u64 0u64 14u64 0u64)",
    );
}

#[test]
fn test_run_folds_a_map_and_a_set_in_the_order_of_their_keys() {
    Carbide::assert_run(
        "key_order",
        "(function keys ((found (List Float64)) (key Float64) (value Bool)) (List Float64) (List::append found key))
         (function main () (List (List Float64))
           (let ((entries (Map::insert (Map::insert (Map::insert (empty (Map Float64 Bool)) 2.0f64 true) -1.5f64 false) 0.0f64 true))
                 (numbers (Set::insert (Set::insert (Set::insert (empty (Set Float64)) 2.0f64) -1.5f64) 2.0f64)))
             (list (Map::fold keys (empty (List Float64)) entries)
                   (Set::fold List::append (empty (List Float64)) numbers))))",
        "(list (list -1.5f64 0.0f64 2.0f64) (list -1.5f64 2.0f64))",
    );
}

#[test]
fn test_run_applies_built_in_functions_with_map_and_fold() {
    Carbide::assert_run(
        "built_in_functions_applied",
        "(struct Results (sizes (List Word64)) (heads (List (Option Char))) (all Bool) (any Bool) (chars (Set Char)))
         (function main () Results
           (let ((lists (list (list 'b' 'a') (empty (List Char)))))
             (Results
               (List::map List::size lists)
               (List::map List::first lists)
               (List::fold and true (list true false))
               (List::fold or false (list false true))
               (List::fold Set::insert (empty (Set Char)) (List::fold List::concat (empty (List Char)) lists)))))",
        "(Results (list 2u64 0u64) (list (Option::Some 'b') (Option::None Char)) false true \
         (Set::insert (Set::insert (empty (Set Char)) 'a') 'b'))",
    );
}

#[test]
fn test_run_nests_loops_inside_other_expressions() {
    Carbide::assert_run(
        "nested_loops",
        "(function double ((x Int32)) Int32 (* x 2i32))
         (function doubled-sum ((sum Int32) (xs (List Int32))) Int32
           (+ sum (List::fold + 0i32 (List::map double xs))))
         (function main () (List Int32)
           (let ((xss (list (list 1i32 2i32) (list 3i32))))
             (list (List::fold doubled-sum 0i32 xss)
                   (List::fold doubled-sum (List::fold doubled-sum 1i32 xss) xss)
                   (match (List::first xss)
                     ((Option::Some xs) (List::fold + 100i32 (List::map double xs)))
                     ((Option::None) 0i32)))))",
        "(list 12i32 25i32 106i32)",
    );
}

#[test]
fn test_run_reports_an_error_from_inside_a_loop() {
    let source: &str = "(function halve ((x Int32)) Int32 (/ x 0i32))
         (function main () (List Int32) (List::map halve (list 1i32)))";
    let outcome: Outcome = Carbide::outcome_on("run", "error_in_map", source);
    assert_eq!(outcome.exit_code, 1, "{outcome:?}");
    assert!(outcome.stderr.contains("Division by zero"), "{outcome:?}");

    let source: &str = "(function main () Int32 (List::fold / 1i32 (list 0i32)))";
    let outcome: Outcome = Carbide::outcome_on("run", "error_in_fold", source);
    assert_eq!(outcome.exit_code, 1, "{outcome:?}");
    assert!(outcome.stderr.contains("1:25"), "{outcome:?}");
}

#[test]
fn test_run_reports_a_value_that_grows_too_large() {
    // Each function joins the list of the one before to itself, which doubles its length.
    let doublings: String = (1..=25)
        .map(|level: u32| {
            let below: u32 = level - 1;
            format!("(function f{level} () (List Int32) (let ((x (f{below}))) (List::concat x x)))\n")
        })
        .collect();
    // The first fails in `f25`, and the second in the `fold` of `main`.
    for (number, (body, location)) in [
        ("(List::size (f25))", ":26:48:"),
        ("(List::size (List::fold List::concat (f24) (list (f23))))", ":27:38:"),
    ]
    .into_iter()
    .enumerate()
    {
        let source: String =
            format!("(function f0 () (List Int32) (list 1i32))\n{doublings}(function main () Word64 {body})");
        let outcome: Outcome = Carbide::outcome_on("run", &format!("value_too_large_{number}"), &source);
        assert_eq!(outcome.exit_code, 1, "{outcome:?}");
        assert!(outcome.stderr.contains(location), "{outcome:?}");
        assert!(
            outcome.stderr.contains("A value would hold more than 16777216 values"),
            "{outcome:?}"
        );
    }
}

#[test]
fn test_run_handles_collections_that_nest_deeply() {
    // Each struct holds a list of the one before, and each function wraps what the one before gives.
    let definitions: String = (1..2_000)
        .map(|level: u32| {
            let below: u32 = level - 1;
            format!(
                "(struct S{level} (next (Set (List S{below}))))
                 (function f{level} () S{level} (S{level} (Set::insert (empty (Set (List S{below}))) (list (f{below})))))"
            )
        })
        .collect();
    let source: String = format!(
        "(struct S0) (function f0 () S0 (S0)) {definitions}
         (function main () Word64 (Set::size (Set::insert (Set::insert (empty (Set S1999)) (f1999)) (f1999))))"
    );
    Carbide::assert_run("deep_collections", &source, "1u64");
}
