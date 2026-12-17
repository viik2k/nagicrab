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
        let outside = value < self.start || value > self.end;
        if self.inside { !outside } else { outside }
    }
}

/// `Option` lets `?` bail on any bad piece; `from_str` attaches the error once.
fn parse(s: &str) -> Option<Range> {
    let (inside, rest) = match s.strip_prefix('@') {
        Some(rest) => (true, rest),
        None => (false, s),
    };
    let (start, end) = match rest.split_once(':') {
        Some((start, end)) => (
            match start {
                "~" => f64::NEG_INFINITY,
                // monitoring-plugins reads `:10` as `0:10`.
                "" => 0.0,
                _ => finite(start)?,
            },
            if end.is_empty() {
                f64::INFINITY
            } else {
                finite(end)?
            },
        ),
        None => (0.0, finite(rest)?),
    };
    (start <= end).then_some(Range { start, end, inside })
}

/// A number, but never inf or NaN: `~` and an empty end are the only infinities.
pub(crate) fn finite(s: &str) -> Option<f64> {
    s.parse().ok().filter(|n: &f64| n.is_finite())
}

impl FromStr for Range {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        parse(s).ok_or_else(|| Error::InvalidRange(s.to_string()))
    }
}

impl fmt::Display for Range {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.inside {
            f.write_str("@")?;
        }
        if self.start == f64::NEG_INFINITY {
            f.write_str("~:")?;
        } else if self.start != 0.0 || self.end == f64::INFINITY {
            // `0:` must keep its start, or it would print as nothing.
            write!(f, "{}:", self.start)?;
        }
        if self.end != f64::INFINITY {
            write!(f, "{}", self.end)?;
        }
        Ok(())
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
    fn empty_start_means_zero() {
        row(":10", [ALERT, OK, OK, ALERT, ALERT]);
        row("@:10", [OK, ALERT, ALERT, OK, OK]);
        row(":", [ALERT, OK, OK, OK, OK]);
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
            (":10", "10"),
            (":", "0:"),
        ] {
            let range: Range = input.parse().unwrap();
            assert_eq!(range.to_string(), want, "{input}");
        }
    }
}
