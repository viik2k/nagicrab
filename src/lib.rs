//! nagicrab: building blocks for Nagios plugins.

use std::fmt;

mod output;
mod perfdata;
mod range;
mod status;
mod timeout;

pub use output::{install_panic_hook, report, report_long, set_verbosity, verbosity};
pub use perfdata::Metric;
pub use range::Range;
pub use status::Status;
pub use timeout::Timeout;

// Variants own a String (not &str) so the error can outlive the input it came from.
#[derive(Debug)]
pub enum Error {
    /// A threshold that is not a valid `[@]start:end` range.
    InvalidRange(String),
    /// A measured value that is not a finite number.
    InvalidValue(String),
    /// A perfdata label that is empty or contains `=`.
    InvalidLabel(String),
    /// A timeout that is not `SECONDS[:STATE]`.
    InvalidTimeout(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::InvalidRange(s) => write!(f, "invalid threshold '{s}'"),
            Error::InvalidValue(s) => write!(f, "invalid value '{s}'"),
            Error::InvalidLabel(s) => write!(f, "invalid perfdata label '{s}'"),
            Error::InvalidTimeout(s) => write!(f, "invalid timeout '{s}'"),
        }
    }
}

impl std::error::Error for Error {}

/// Parses a measured value. Same rule as range endpoints: finite numbers only.
pub fn parse_value(s: &str) -> Result<f64, Error> {
    range::finite(s).ok_or_else(|| Error::InvalidValue(s.to_string()))
}

/// Parses the command line like `A::parse()`, except that a usage error prints one
/// `UNKNOWN:` line and exits 3: clap's own exit code, 2, would read as CRITICAL.
/// `--help` and `--version` still print to stdout and exit 0.
#[cfg(feature = "cli")]
pub fn parse_args<A: clap::Parser>() -> A {
    match A::try_parse() {
        Ok(args) => args,
        // clap reports --help and --version as errors that print to stdout and exit 0.
        Err(e) if !e.use_stderr() => e.exit(),
        Err(e) => {
            // Bound to a variable: `paragraph` borrows from it, so it must stay alive.
            let rendered = e.to_string();
            // First paragraph only (no usage or tips), folded onto one line.
            let paragraph = rendered.split("\n\n").next().unwrap_or_default();
            let summary: Vec<&str> = paragraph.lines().map(str::trim).collect();
            let summary = summary.join(" ");
            report(Status::Unknown, summary.trim_start_matches("error: "), &[]);
            std::process::exit(Status::Unknown as i32)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_value_rejects_non_finite() {
        assert_eq!(parse_value("-40").unwrap(), -40.0);
        for s in ["NaN", "inf", "abc", ""] {
            assert!(parse_value(s).is_err(), "{s:?}");
        }
    }
}
