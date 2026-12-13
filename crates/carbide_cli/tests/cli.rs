//! End-to-end tests of the `carbide` binary.
use std::fs::{create_dir_all, write};
use std::path::PathBuf;
use std::process::{Command, Output};

struct Outcome {
    exit_code: i32,
    stdout: String,
    stderr: String,
}

/// Writes `source` to a file of its own and runs `carbide <subcommand>` on it. The file is called `program.cb`.
fn carbide(subcommand: &str, test_name: &str, source: &str) -> Outcome {
    let directory: PathBuf = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(test_name);
    create_dir_all(&directory).unwrap();
    let program_path: PathBuf = directory.join("program.cb");
    write(&program_path, source).unwrap();
    let output: Output = Command::new(env!("CARGO_BIN_EXE_carbide"))
        .arg(subcommand)
        .arg(&program_path)
        .output()
        .unwrap();
    outcome(&output, &program_path.display().to_string())
}

fn outcome(output: &Output, program_path: &str) -> Outcome {
    Outcome {
        exit_code: output.status.code().unwrap(),
        stdout: String::from_utf8(output.stdout.clone()).unwrap(),
        stderr: String::from_utf8(output.stderr.clone())
            .unwrap()
            .replace(program_path, "program.cb"),
    }
}

fn assert_run(test_name: &str, source: &str, expected_output: &str) {
    let outcome: Outcome = carbide("run", test_name, source);
    assert_eq!((outcome.exit_code, outcome.stderr.as_str()), (0, ""));
    assert_eq!(outcome.stdout, format!("{expected_output}\n"));
}

#[test]
fn test_run_prints_primitives() {
    assert_run("unit", "(function main () () ())", "()");
    assert_run("bool", "(function main () Bool true)", "true");
    assert_run("int", "(function main () Int32 (+ 40i32 2i32))", "42i32");
    assert_run("float", "(function main () Float64 (/ 1.0f64 4.0f64))", "0.25f64");
    assert_run(
        "infinity",
        "(function main () Float64 Float64_INFINITY)",
        "Float64_INFINITY",
    );
    assert_run(
        "negative infinity",
        "(function main () Float32 -Float32_INFINITY)",
        "-Float32_INFINITY",
    );
    assert_run("not a number", "(function main () Float64 +Float64_NAN)", "Float64_NAN");
    assert_run("char", "(function main () Char '\\n')", "'\\n'");
    assert_run(
        "string",
        "(function main () String \"hi \\\"you\\\"\")",
        "\"hi \\\"you\\\"\"",
    );
}

#[test]
fn test_run_prints_structs_enums_and_new_types() {
    let source: &str = "(struct Point (x Float64) (y Float64))
(enum Shape (Circle Float64) (Dot))
(new-type Meters Float64)
(new-type Distance Meters)";
    assert_run(
        "struct",
        &format!("{source} (function main () Point (Point 1.0f64 2.5f64))"),
        "(Point 1.0f64 2.5f64)",
    );
    assert_run(
        "enum_payload",
        &format!("{source} (function main () Shape (Shape::Circle 2.0f64))"),
        "(Shape::Circle 2.0f64)",
    );
    assert_run(
        "enum_nullary",
        &format!("{source} (function main () Shape Shape::Dot)"),
        "Shape::Dot",
    );
    assert_run(
        "new_type",
        &format!("{source} (function main () Distance (Distance (Meters 3.0f64)))"),
        "(Distance (Meters 3.0f64))",
    );
}

#[test]
fn test_run_calls_functions_and_matches() {
    assert_run(
        "match",
        "(enum Shape (Circle Float64) (Square Float64))
(function area ((shape Shape)) Float64
  (match shape ((Shape::Circle r) (* r r)) ((Shape::Square s) (* s s))))
(function main () Float64 (area (Shape::Square 3.0f64)))",
        "9.0f64",
    );
}

#[test]
fn test_check_succeeds_silently_without_main() {
    let outcome: Outcome = carbide("check", "check_ok", "(function other () Int32 1i32)");
    assert_eq!(
        (outcome.exit_code, outcome.stdout.as_str(), outcome.stderr.as_str()),
        (0, "", "")
    );
}

#[test]
fn test_check_does_not_run_the_program() {
    let outcome: Outcome = carbide("check", "check_no_run", "(function main () Int32 (/ 1i32 0i32))");
    assert_eq!(
        (outcome.exit_code, outcome.stdout.as_str(), outcome.stderr.as_str()),
        (0, "", "")
    );
}

#[test]
fn test_parse_error() {
    let outcome: Outcome = carbide("run", "parse_error", "(function main () Int32\n  (+ 1i32 2i32)))");
    assert_eq!(outcome.exit_code, 1);
    assert_eq!(outcome.stdout, "");
    assert_eq!(
        outcome.stderr,
        "program.cb:2:17: error: Unexpected `)`\n  |\n2 |   (+ 1i32 2i32)))\n  |                 ^\n"
    );
}

#[test]
fn test_check_reports_type_error_with_location() {
    let outcome: Outcome = carbide("check", "type_error", "(function main () Int32\n  true)");
    assert_eq!(outcome.exit_code, 1);
    assert_eq!(
        outcome.stderr,
        "program.cb:2:3: error: Expected type `Int32`, found `Bool`\n  |\n2 |   true)\n  |   ^^^^\n"
    );
}

#[test]
fn test_run_reports_type_error() {
    let outcome: Outcome = carbide("run", "run_type_error", "(function main () Int32 missing)");
    assert_eq!(outcome.exit_code, 1);
    assert!(outcome
        .stderr
        .starts_with("program.cb:1:25: error: Variable `missing` is not defined"));
}

#[test]
fn test_missing_main_is_a_compile_error() {
    let outcome: Outcome = carbide("run", "no_main", "(function other () Int32 1i32)");
    assert_eq!(outcome.exit_code, 1);
    assert_eq!(
        outcome.stderr,
        "program.cb: error: The program has no function 'main' to run\n"
    );
}

#[test]
fn test_main_with_parameters_is_a_compile_error() {
    let outcome: Outcome = carbide("run", "main_parameters", "(function main ((a Int32)) Int32 a)");
    assert_eq!(outcome.exit_code, 1);
    assert!(outcome.stderr.contains("takes 1 parameters, but must take none"));
}

#[test]
fn test_runtime_errors() {
    let cases: [(&str, &str, &str); 3] = [
        ("divide", "(/ 1i32 0i32)", "Division by zero"),
        ("overflow", "(+ 2147483647i32 1i32)", "Integer overflow"),
        ("sqrt", "(sqrt -1.0f64)", "Square root of a negative number"),
    ];
    for (test_name, body, message) in cases {
        let return_type: &str = if test_name == "sqrt" { "Float64" } else { "Int32" };
        let outcome: Outcome = carbide("run", test_name, &format!("(function main () {return_type} {body})"));
        assert_eq!(outcome.exit_code, 1);
        assert_eq!(outcome.stdout, "");
        assert_eq!(outcome.stderr, format!("program.cb: error: runtime error: {message}\n"));
    }
}

#[test]
fn test_unreadable_file() {
    let output: Output = Command::new(env!("CARGO_BIN_EXE_carbide"))
        .args(["run", "/nonexistent/program.cb"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8(output.stderr)
        .unwrap()
        .starts_with("carbide: cannot read `/nonexistent/program.cb`"));
}

#[test]
fn test_usage_errors() {
    let cases: [(&[&str], &str); 4] = [
        (&[], "carbide: no command given"),
        (&["build", "a.cb"], "carbide: unknown command `build`"),
        (&["run"], "carbide: `run` needs the path of a `.cb` file"),
        (&["check", "a.cb", "b.cb"], "carbide: unexpected argument `b.cb`"),
    ];
    for (arguments, message) in cases {
        let output: Output = Command::new(env!("CARGO_BIN_EXE_carbide"))
            .args(arguments)
            .output()
            .unwrap();
        let stderr: String = String::from_utf8(output.stderr).unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(stderr.starts_with(message), "{stderr}");
        assert!(stderr.contains("Usage:"));
    }
}

#[cfg(unix)]
#[test]
fn test_non_unicode_argument_is_a_usage_error() {
    use std::os::unix::ffi::OsStrExt;
    let output: Output = Command::new(env!("CARGO_BIN_EXE_carbide"))
        .arg("run")
        .arg(std::ffi::OsStr::from_bytes(b"bad\xff.cb"))
        .output()
        .unwrap();
    let outcome: Outcome = outcome(&output, "no such path");
    assert_eq!(outcome.exit_code, 2);
    assert!(outcome
        .stderr
        .starts_with("carbide: argument `bad\u{FFFD}.cb` is not valid Unicode"));
}

#[cfg(target_os = "linux")]
#[test]
fn test_a_failure_to_write_the_result_is_reported() {
    let directory: PathBuf = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("full_disk");
    create_dir_all(&directory).unwrap();
    let program_path: PathBuf = directory.join("program.cb");
    write(&program_path, "(function main () Int32 1i32)").unwrap();
    let output: Output = Command::new(env!("CARGO_BIN_EXE_carbide"))
        .arg("run")
        .arg(&program_path)
        .stdout(std::fs::File::create("/dev/full").unwrap())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).starts_with("carbide: cannot write the result:"));
}

#[test]
fn test_run_prints_lists_options_sets_and_maps() {
    for (test_name, return_type, body, expected_output) in [
        (
            "empty_list",
            "(List Int32)",
            "(empty (List Int32))",
            "(empty (List Int32))",
        ),
        ("list", "(List Int32)", "(list 1i32 2i32 3i32)", "(list 1i32 2i32 3i32)"),
        (
            "some",
            "(Option Float64)",
            "(Option::Some 1.5f64)",
            "(Option::Some 1.5f64)",
        ),
        (
            "none",
            "(Option Float64)",
            "(Option::None Float64)",
            "(Option::None Float64)",
        ),
        ("empty_set", "(Set Char)", "(empty (Set Char))", "(empty (Set Char))"),
        (
            "set",
            "(Set Char)",
            "(insert (insert (empty (Set Char)) 'b') 'a')",
            "(insert (insert (empty (Set Char)) 'a') 'b')",
        ),
        (
            "map",
            "(Map String Int32)",
            "(insert (insert (empty (Map String Int32)) \"b\" 2i32) \"a\" 1i32)",
            "(insert (insert (empty (Map String Int32)) \"a\" 1i32) \"b\" 2i32)",
        ),
    ] {
        assert_run(
            test_name,
            &format!("(function main () {return_type} {body})"),
            expected_output,
        );
    }
}

#[test]
fn test_what_run_prints_for_collections_is_a_program_with_the_same_result() {
    let source: &str = "(struct Point (x Int32) (y Int32))
(function main () (Map String (List (Option Point)))
  (insert (insert (empty (Map String (List (Option Point))))
    \"origin\" (list (Option::Some (Point 0i32 0i32)) (Option::None Point)))
    \"empty\" (empty (List (Option Point)))))";
    let first: Outcome = carbide("run", "round_trip_first", source);
    assert_eq!(first.exit_code, 0, "{}", first.stderr);
    let printed: &str = first.stdout.trim_end();
    let second: Outcome = carbide(
        "run",
        "round_trip_second",
        &format!("(struct Point (x Int32) (y Int32)) (function main () (Map String (List (Option Point))) {printed})"),
    );
    assert_eq!((second.exit_code, second.stderr.as_str()), (0, ""));
    assert_eq!(second.stdout, first.stdout);
}

#[test]
fn test_run_sums_the_squares_of_a_list() {
    assert_run(
        "sum_of_squares",
        "(function square ((x Float64)) Float64 (* x x))
(function sum-of-squares ((values (List Float64))) Float64
  (fold + 0.0f64 (map square values)))
(function main () Float64 (sum-of-squares (list 1.0f64 2.0f64 3.0f64)))",
        "14.0f64",
    );
}

#[test]
fn test_run_looks_things_up_and_matches_on_options() {
    assert_run(
        "lookup",
        "(function describe ((found (Option Int32))) String
  (match found ((Option::Some number) \"found\") (Option::None \"missing\")))
(function main () (List String)
  (let ((ages (insert (insert (empty (Map String Int32)) \"ann\" 31i32) \"bob\" 27i32)))
    (list (describe (get ages \"ann\")) (describe (get ages \"cy\")))))",
        "(list \"found\" \"missing\")",
    );
}

#[test]
fn test_check_reports_collection_type_errors() {
    let outcome: Outcome = carbide(
        "check",
        "collection_type_error",
        "(function main () (List Int32)\n  (list 1i32 true))",
    );
    assert_eq!(outcome.exit_code, 1);
    assert_eq!(
        outcome.stderr,
        "program.cb:2:3: error: Built-in function `list` needs one or more elements of the same type, found `Int32`, `Bool`\n  |\n2 |   (list 1i32 true))\n  |   ^^^^^^^^^^^^^^^^\n"
    );
}

#[test]
fn test_check_rejects_a_function_that_calls_itself_through_map() {
    let outcome: Outcome = carbide(
        "check",
        "map_cycle",
        "(function again ((x Int32)) Int32\n  (match (first (map again (list x))) ((Option::Some y) y) (Option::None 0i32)))",
    );
    assert_eq!(outcome.exit_code, 1);
    assert!(outcome
        .stderr
        .starts_with("program.cb:2:22: error: Recursion is not supported, but functions call each other in a cycle: `again` -> `again`"));
}

#[test]
fn test_run_reports_a_runtime_error_inside_map() {
    let outcome: Outcome = carbide(
        "run",
        "map_runtime_error",
        "(function invert ((x Int32)) Int32 (/ 1i32 x))
(function main () (List Int32) (map invert (list 1i32 0i32)))",
    );
    assert_eq!(outcome.exit_code, 1);
    assert_eq!(outcome.stdout, "");
    assert_eq!(outcome.stderr, "program.cb: error: runtime error: Division by zero\n");
}

#[test]
fn test_run_folds_over_a_map_with_a_function_of_three_parameters() {
    assert_run(
        "fold_over_a_map",
        "(function total ((sum Int32) (key String) (value Int32)) Int32 (+ sum value))
(function main () Int32
  (fold total 0i32 (insert (insert (empty (Map String Int32)) \"a\" 1i32) \"b\" 2i32)))",
        "3i32",
    );
}

#[test]
fn test_run_gets_from_a_list_by_index() {
    for (test_name, list, index, expected_output) in [
        (
            "get_from_empty_list",
            "(empty (List Int32))",
            "0u64",
            "(Option::None Int32)",
        ),
        ("get_first", "(list 7i32 8i32)", "0u64", "(Option::Some 7i32)"),
        ("get_last", "(list 7i32 8i32)", "1u64", "(Option::Some 8i32)"),
        ("get_past_the_end", "(list 7i32 8i32)", "2u64", "(Option::None Int32)"),
        (
            "get_far_past_the_end",
            "(list 7i32 8i32)",
            "18446744073709551615u64",
            "(Option::None Int32)",
        ),
    ] {
        assert_run(
            test_name,
            &format!("(function main () (Option Int32) (get {list} {index}))"),
            expected_output,
        );
    }
}

#[test]
fn test_run_orders_the_keys_of_sets_and_maps_by_structure() {
    let types: &str = "(struct Point (x Int32) (y Int32)) (enum Color (Red) (Green) (Custom Int32))";
    for (test_name, return_type, body, expected_output) in [
        (
            "set_of_enums",
            "(Set Color)",
            "(insert (insert (insert (empty (Set Color)) (Color::Custom 5i32)) Color::Green) Color::Red)",
            "(insert (insert (insert (empty (Set Color)) Color::Red) Color::Green) (Color::Custom 5i32))",
        ),
        (
            "map_of_structs",
            "(Map Point String)",
            "(insert (insert (empty (Map Point String)) (Point 2i32 0i32) \"b\") (Point 1i32 9i32) \"a\")",
            "(insert (insert (empty (Map Point String)) (Point 1i32 9i32) \"a\") (Point 2i32 0i32) \"b\")",
        ),
        (
            "set_of_options",
            "(Set (Option Int32))",
            "(insert (insert (empty (Set (Option Int32))) (Option::Some 1i32)) (Option::None Int32))",
            "(insert (insert (empty (Set (Option Int32))) (Option::None Int32)) (Option::Some 1i32))",
        ),
    ] {
        assert_run(
            test_name,
            &format!("{types} (function main () {return_type} {body})"),
            expected_output,
        );
    }
}

#[test]
fn test_check_accepts_host_functions() {
    let outcome: Outcome = carbide(
        "check",
        "host_check",
        "(function-host distance ((x Float64) (y Float64)) Float64) \
         (function main () Float64 (distance 1.0f64 2.0f64))",
    );
    assert_eq!(
        (outcome.exit_code, outcome.stdout.as_str(), outcome.stderr.as_str()),
        (0, "", "")
    );
}

#[test]
fn test_run_ignores_host_functions_that_the_program_does_not_call() {
    assert_run(
        "host_unused",
        "(function-host distance ((x Float64) (y Float64)) Float64) (function main () Int32 7i32)",
        "7i32",
    );
}

#[test]
fn test_run_reports_a_host_function_that_nobody_provides() {
    let outcome: Outcome = carbide(
        "run",
        "host_unbound",
        "(function-host distance ((x Float64) (y Float64)) Float64) \
         (function main () Float64 (distance 1.0f64 2.0f64))",
    );
    assert_eq!(outcome.exit_code, 1);
    assert_eq!(
        outcome.stderr,
        "program.cb: error: runtime error: Host function `distance` is not registered\n"
    );
}

#[test]
fn test_host_function_errors_are_reported_with_a_location() {
    let outcome: Outcome = carbide(
        "check",
        "host_type_error",
        "(function-host distance ((x Float64)) Float64)\n(function main () Float64 (distance true))",
    );
    assert_eq!(outcome.exit_code, 1);
    assert!(outcome.stderr.starts_with("program.cb:2:"), "{}", outcome.stderr);
}

#[test]
fn test_host_functions_cannot_use_collections() {
    let outcome: Outcome = carbide(
        "check",
        "host_collection",
        "(function-host path () (List Float64))\n(function main () Int32 1i32)",
    );
    assert_eq!(outcome.exit_code, 1);
    assert!(outcome.stderr.starts_with("program.cb:1:"), "{}", outcome.stderr);
    assert!(
        outcome.stderr.contains("cannot use the type `(List Float64)`"),
        "{}",
        outcome.stderr
    );
}
