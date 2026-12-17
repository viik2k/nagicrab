//! nagicrab: building blocks for Nagios plugins.

use std::fmt;
use std::io::Write;
use std::process::ExitCode;
use std::time::Duration;

mod perfdata;
mod range;
mod status;

pub use perfdata::Metric;
pub use range::Range;
pub use status::Status;

// Variants own a String (not &str) so the error can outlive the input it came from.
#[derive(Debug)]
pub enum Error {
    /// A threshold that is not a valid `[@]start:end` range.
    InvalidRange(String),
    /// A measured value that is not a finite number.
    InvalidValue(String),
    /// A perfdata label containing `=`.
    InvalidLabel(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::InvalidRange(s) => write!(f, "invalid threshold '{s}'"),
            Error::InvalidValue(s) => write!(f, "invalid value '{s}'"),
            Error::InvalidLabel(s) => write!(f, "invalid perfdata label '{s}'"),
        }
    }
}

impl std::error::Error for Error {}

/// Parses a measured value. Same rule as range endpoints: finite numbers only.
pub fn parse_value(s: &str) -> Result<f64, Error> {
    range::finite(s).ok_or_else(|| Error::InvalidValue(s.to_string()))
}

/// Prints the plugin's output line and returns the exit code that matches it.
pub fn report(status: Status, summary: &str, metrics: &[Metric]) -> ExitCode {
    println!("{}", line(status, summary, metrics));
    status.into()
}

/// `STATUS: summary | perfdata`, without ` | ` when there are no metrics.
fn line(status: Status, summary: &str, metrics: &[Metric]) -> String {
    if metrics.is_empty() {
        return format!("{status}: {summary}");
    }
    let perfdata: Vec<String> = metrics.iter().map(Metric::to_string).collect();
    format!("{status}: {summary} | {}", perfdata.join(" "))
}

/// Makes any panic print `UNKNOWN: internal error: <message>` and exit 3, never 101.
pub fn install_panic_hook() {
    // Boxed and 'static: the hook is stored globally and outlives every stack frame.
    std::panic::set_hook(Box::new(|info| {
        let msg = info.payload_as_str().unwrap_or("panic");
        // Ignore write errors: panicking inside the hook would abort instead of exiting 3.
        let _ = writeln!(
            std::io::stdout(),
            "{}: internal error: {msg}",
            Status::Unknown
        );
        std::process::exit(Status::Unknown as i32);
    }));
}

/// Backs a plugin's `-t`: after `timeout`, prints `UNKNOWN: timed out after Ns` and exits 3,
/// whatever the plugin is blocked on. Call it once, early in `main`.
// ponytail: a plugin that reports in the same instant the timer fires could print a second
// line; Nagios only reads the first, but the exit code would be 3. Fine at whole-second timeouts.
pub fn set_timeout(timeout: Duration) {
    std::thread::spawn(move || {
        std::thread::sleep(timeout);
        let _ = writeln!(
            std::io::stdout(),
            "{}: timed out after {}s",
            Status::Unknown,
            timeout.as_secs_f64()
        );
        std::process::exit(Status::Unknown as i32);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_without_metrics_has_no_pipe() {
        assert_eq!(line(Status::Unknown, "boom", &[]), "UNKNOWN: boom");
    }

    #[test]
    fn line_joins_metrics_with_one_space() {
        let metrics = [
            Metric::new("a", 1.0).unwrap(),
            Metric::new("b", 2.0).unwrap(),
        ];
        assert_eq!(line(Status::Ok, "fine", &metrics), "OK: fine | a=1 b=2");
    }

    #[test]
    fn parse_value_rejects_non_finite() {
        assert_eq!(parse_value("-40").unwrap(), -40.0);
        for s in ["NaN", "inf", "abc", ""] {
            assert!(parse_value(s).is_err(), "{s:?}");
        }
    }
}
