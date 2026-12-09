use std::cmp::Ordering;
use std::fmt;
use std::process::ExitCode;

use crate::Range;

/// A plugin result. The discriminants are the Nagios exit codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Ok = 0,
    Warning = 1,
    Critical = 2,
    Unknown = 3,
}

impl Status {
    /// Checks `value` against crit first, then warn. A non-finite value is Unknown.
    // Range is Copy, so Option<Range> is too: passing by value costs nothing.
    pub fn evaluate(value: f64, warn: Option<Range>, crit: Option<Range>) -> Status {
        if !value.is_finite() {
            Status::Unknown
        } else if crit.is_some_and(|r| r.alerts(value)) {
            Status::Critical
        } else if warn.is_some_and(|r| r.alerts(value)) {
            Status::Warning
        } else {
            Status::Ok
        }
    }

    /// Rank for worst-of. Not the exit code: Unknown (3) must rank below Warning (1).
    fn severity(self) -> u8 {
        match self {
            Status::Ok => 0,
            Status::Unknown => 1,
            Status::Warning => 2,
            Status::Critical => 3,
        }
    }
}

/// Worst-of order, so `a.max(b)` is the worse result: Critical > Warning > Unknown > Ok.
impl Ord for Status {
    fn cmp(&self, other: &Self) -> Ordering {
        self.severity().cmp(&other.severity())
    }
}

impl PartialOrd for Status {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl From<Status> for ExitCode {
    fn from(status: Status) -> Self {
        ExitCode::from(status as u8)
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Status::Ok => "OK",
            Status::Warning => "WARNING",
            Status::Critical => "CRITICAL",
            Status::Unknown => "UNKNOWN",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_codes_match_nagios() {
        let codes = [
            Status::Ok,
            Status::Warning,
            Status::Critical,
            Status::Unknown,
        ]
        .map(|s| s as u8);
        assert_eq!(codes, [0, 1, 2, 3]);
    }

    #[test]
    fn worst_of_order() {
        let mut all = [
            Status::Critical,
            Status::Ok,
            Status::Warning,
            Status::Unknown,
        ];
        all.sort();
        assert_eq!(
            all,
            [
                Status::Ok,
                Status::Unknown,
                Status::Warning,
                Status::Critical
            ]
        );
        assert_eq!(Status::Unknown.max(Status::Warning), Status::Warning);
        assert_eq!(Status::Ok.max(Status::Unknown), Status::Unknown);
    }

    fn eval(value: f64) -> Status {
        Status::evaluate(value, "10".parse().ok(), "20".parse().ok())
    }

    #[test]
    fn evaluate_checks_crit_before_warn() {
        assert_eq!(eval(5.0), Status::Ok);
        assert_eq!(eval(15.0), Status::Warning);
        // 25 breaks both ranges: crit must win.
        assert_eq!(eval(25.0), Status::Critical);
    }

    #[test]
    fn evaluate_without_thresholds_is_ok() {
        assert_eq!(Status::evaluate(1e9, None, None), Status::Ok);
    }

    #[test]
    fn evaluate_non_finite_is_unknown() {
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(eval(value), Status::Unknown, "{value}");
        }
    }
}
