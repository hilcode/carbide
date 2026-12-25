use std::process::Command;
use std::process::Output;

#[test]
fn test_prints_banner() {
    let output: Output = Command::new(env!("CARGO_BIN_EXE_carbide")).output().unwrap();

    assert!(output.status.success());
    assert_eq!(String::from_utf8(output.stdout).unwrap(), "Carbide CLI\n");
}
