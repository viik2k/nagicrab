#![expect(
    dead_code,
    unused_variables,
    reason = "phase 1 stubs, remove in phase 2"
)]

use std::fmt;
use std::str::FromStr;

use crate::Error;

/// A Nagios threshold range: `[@]start:end`, endpoints inclusive.
#[derive(Debug, Clone, Copy)]
pub struct Range {
    start: f64,
    end: f64,
    /// `@` prefix: alert when the value is inside the range instead of outside.
    inside: bool,
}

impl Range {
    /// True if `value` should raise an alert under this range.
    // Range is Copy, so taking `self` by value is free and avoids a borrow.
    pub fn alerts(self, value: f64) -> bool {
        todo!()
    }
}

impl FromStr for Range {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        todo!()
    }
}

impl fmt::Display for Range {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        todo!()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALERT: bool = true;
    const OK: bool = false;

    /// One row of the spec table, checked at the values -1, 0, 10, 15, 25.
    fn row(threshold: &str, expected: [bool; 5]) {
        let range: Range = threshold.parse().unwrap();
        for (value, want) in [-1.0, 0.0, 10.0, 15.0, 25.0].into_iter().zip(expected) {
            assert_eq!(range.alerts(value), want, "{threshold} at {value}");
        }
    }

    fn rejects(s: &str) {
        assert!(s.parse::<Range>().is_err(), "{s:?} should be rejected");
    }

    #[test]
    fn bare_end_alerts_outside_zero_to_end() {
        row("10", [ALERT, OK, OK, ALERT, ALERT]);
    }

    #[test]
    fn open_end_alerts_below_start() {
        row("10:", [ALERT, ALERT, OK, OK, OK]);
    }

    #[test]
    fn tilde_start_alerts_above_end() {
        row("~:10", [OK, OK, OK, ALERT, ALERT]);
    }

    #[test]
    fn start_end_alerts_outside() {
        row("10:20", [ALERT, ALERT, OK, OK, ALERT]);
    }

    #[test]
    fn at_prefix_alerts_inside() {
        row("@10:20", [OK, OK, ALERT, ALERT, OK]);
    }

    #[test]
    fn rejects_start_after_end() {
        rejects("20:10");
    }

    #[test]
    fn rejects_empty() {
        rejects("");
    }

    #[test]
    fn rejects_non_numeric() {
        rejects("abc");
    }

    #[test]
    fn rejects_non_numeric_end() {
        rejects("10:abc");
    }

    #[test]
    fn rejects_bare_at() {
        rejects("@");
    }

    #[test]
    fn rejects_non_finite() {
        for s in ["inf:", "NaN", "~:inf", "-inf:0", "infinity"] {
            rejects(s);
        }
    }

    #[test]
    fn display_is_canonical() {
        for (input, want) in [
            ("0:10", "10"),
            ("10", "10"),
            ("10:", "10:"),
            ("~:10", "~:10"),
            ("@10:20", "@10:20"),
            ("-30:-5", "-30:-5"),
        ] {
            let range: Range = input.parse().unwrap();
            assert_eq!(range.to_string(), want, "{input}");
        }
    }
}
