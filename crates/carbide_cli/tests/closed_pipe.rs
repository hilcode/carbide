//! What `carbide` does when the reader of its output is gone.
//!
//! This test has a binary of its own, so that it is the only one in its process. A process that another test starts
//! would hold a copy of the read end of the pipe for a moment, and writing would then succeed.

use std::fs::write;
use std::io::{pipe, PipeReader, PipeWriter};
use std::path::PathBuf;
use std::process::{Command, Output};

#[test]
fn test_a_reader_that_went_away_is_not_reported() {
    let program_path: PathBuf = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("closed_pipe.cb");
    write(&program_path, "(function main () Int32 1i32)").unwrap();
    let (reader, writer): (PipeReader, PipeWriter) = pipe().unwrap();
    drop(reader);
    let output: Output = Command::new(env!("CARGO_BIN_EXE_carbide"))
        .arg("run")
        .arg(program_path)
        .stdout(writer)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(String::from_utf8(output.stderr).unwrap(), "");
}
