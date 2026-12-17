use std::process::Command;

/// Runs check_dummy. Returns its exit code and stdout, which must be exactly one line.
fn run(args: &[&str]) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_check_dummy"))
        .args(args)
        .output()
        .unwrap();
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert_eq!(stdout.lines().count(), 1, "not one line: {stdout:?}");
    (out.status.code().unwrap(), stdout)
}

#[test]
fn ok_inside_thresholds() {
    let (code, out) = run(&["--value", "5", "-w", "10", "-c", "20"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.starts_with("OK:"), "{out}");
    assert!(out.contains("value=5;10;20"), "{out}");
}

#[test]
fn warning_outside_warn() {
    let (code, out) = run(&["--value", "15", "-w", "10", "-c", "20"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.starts_with("WARNING:"), "{out}");
}

#[test]
fn critical_outside_crit() {
    let (code, out) = run(&["--value", "25", "-w", "10", "-c", "20"]);
    assert_eq!(code, 2, "{out}");
    assert!(out.starts_with("CRITICAL:"), "{out}");
}

#[test]
fn negative_thresholds_and_quoted_label() {
    let (code, out) = run(&[
        "--value",
        "-40",
        "-w",
        "-30:-5",
        "-c",
        "-50:0",
        "--label",
        "Room 1 Mic",
    ]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("'Room 1 Mic'=-40;-30:-5;-50:0"), "{out}");
}

#[test]
fn nan_is_unknown() {
    let (code, out) = run(&["--value", "NaN"]);
    assert_eq!(code, 3, "{out}");
    assert!(out.starts_with("UNKNOWN:"), "{out}");
}

#[test]
fn empty_label_is_unknown() {
    let (code, out) = run(&["--value", "5", "--label", ""]);
    assert_eq!(code, 3, "{out}");
    assert!(out.contains("invalid perfdata label"), "{out}");
}

#[test]
fn empty_range_start_is_zero() {
    let (code, out) = run(&["--value", "-1", "-c", ":10"]);
    assert_eq!(code, 2, "{out}");
    assert!(out.contains("value=-1;;10"), "{out}");
}

#[test]
fn bad_threshold_is_unknown() {
    let (code, out) = run(&["--value", "5", "-w", "20:10"]);
    assert_eq!(code, 3, "{out}");
    assert!(out.starts_with("UNKNOWN:"), "{out}");
    assert!(out.contains("invalid threshold"), "{out}");
}

#[test]
fn usage_error_is_unknown_not_critical() {
    let (code, out) = run(&["--bogus"]);
    assert_eq!(code, 3, "{out}");
    assert!(out.starts_with("UNKNOWN:"), "{out}");
}

#[test]
fn missing_value_names_the_flag_on_one_line() {
    let (code, out) = run(&[]);
    assert_eq!(code, 3, "{out}");
    assert!(out.contains("--value"), "{out}");
}

#[test]
fn help_and_version_exit_zero() {
    for flag in ["--help", "--version"] {
        let status = Command::new(env!("CARGO_BIN_EXE_check_dummy"))
            .arg(flag)
            .output()
            .unwrap()
            .status;
        assert_eq!(status.code(), Some(0), "{flag}");
    }
}
