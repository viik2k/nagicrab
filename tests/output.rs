//! The panic hook and the timeout thread call process::exit, so each test re-runs its
//! own test binary with NAGICRAB_CHILD set to the test's name, and the child does the
//! exiting. Its stdout also carries libtest's own lines, hence `contains`.

use std::process::{Command, Output};
use std::thread;
use std::time::Duration;

use nagicrab::{Status, Timeout};

/// In the parent, runs `test` as a child and returns its output. None in the child.
fn child(test: &str) -> Option<Output> {
    if std::env::var("NAGICRAB_CHILD").as_deref() == Ok(test) {
        return None;
    }
    Some(
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", test, "--nocapture"])
            .env("NAGICRAB_CHILD", test)
            .output()
            .unwrap(),
    )
}

fn timeout(s: &str) -> Timeout {
    s.parse().unwrap()
}

#[test]
fn panic_exits_unknown() {
    let Some(out) = child("panic_exits_unknown") else {
        nagicrab::install_panic_hook();
        // A multi-line message, like assert_eq!'s, must still come out as one line.
        panic!("boom|\nsecond line");
    };
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(3), "{stdout}");
    assert!(
        stdout.contains("UNKNOWN: internal error: boom/ second line\n"),
        "{stdout}"
    );
}

#[test]
fn timeout_reports_and_exits_with_its_state() {
    let Some(out) = child("timeout_reports_and_exits_with_its_state") else {
        timeout("1:UNKNOWN").start();
        thread::sleep(Duration::from_secs(10));
        unreachable!("the timeout should have exited");
    };
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(3), "{stdout}");
    assert!(stdout.contains("UNKNOWN: timed out after 1s\n"), "{stdout}");
}

#[test]
fn timeout_after_a_result_stays_quiet() {
    let Some(out) = child("timeout_after_a_result_stays_quiet") else {
        timeout("1").start();
        nagicrab::report(Status::Ok, "done", &[]);
        // Outlive the timeout: it must see the result and print nothing.
        thread::sleep(Duration::from_secs(2));
        std::process::exit(0);
    };
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    assert!(stdout.contains("OK: done\n"), "{stdout}");
    assert!(!stdout.contains("timed out"), "{stdout}");
}

#[test]
fn second_report_is_dropped_and_keeps_the_first_code() {
    let Some(out) = child("second_report_is_dropped_and_keeps_the_first_code") else {
        nagicrab::report(Status::Warning, "first", &[]);
        let code = nagicrab::report(Status::Critical, "second", &[]);
        let same = code == Status::Warning.into();
        std::process::exit(if same { 0 } else { 9 });
    };
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    assert!(stdout.contains("WARNING: first\n"), "{stdout}");
    assert!(!stdout.contains("second"), "{stdout}");
}

#[test]
fn verbose_goes_to_stderr_only() {
    let Some(out) = child("verbose_goes_to_stderr_only") else {
        nagicrab::verbose!(1, "hidden");
        nagicrab::set_verbosity(2);
        nagicrab::verbose!(2, "shown {}", 2);
        nagicrab::verbose!(3, "too detailed");
        std::process::exit(0);
    };
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(stderr, "shown 2\n");
    assert!(!stdout.contains("shown"), "{stdout}");
}
