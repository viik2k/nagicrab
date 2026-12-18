use std::fmt;

use crate::output::one_line;
use crate::{Error, Range};

/// One perfdata metric: `'label'=value[UOM];warn;crit;min;max`.
#[derive(Debug)]
pub struct Metric {
    /// Private so the checks in `new` can't be bypassed.
    label: String,
    /// NaN or inf prints as `U`: perfdata's "could not be determined".
    pub value: f64,
    /// Unit of measure, e.g. `dB`. Empty for none. Not validated.
    pub uom: String,
    pub warn: Option<Range>,
    pub crit: Option<Range>,
    /// Left out if NaN or inf, like `None`.
    pub min: Option<f64>,
    pub max: Option<f64>,
}

impl Metric {
    /// A metric with only label and value set. Rejects labels that are empty or contain `=`.
    // `impl Into<String>` takes a &str or a String; a String moves in without a copy.
    pub fn new(label: impl Into<String>, value: f64) -> Result<Self, Error> {
        let label = label.into();
        if label.is_empty() || label.contains('=') {
            return Err(Error::InvalidLabel(label));
        }
        Ok(Metric {
            label,
            value,
            uom: String::new(),
            warn: None,
            crit: None,
            min: None,
            max: None,
        })
    }
}

impl fmt::Display for Metric {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // A label may come from a device: keep it from splitting the output line.
        let label = one_line(&self.label);
        if label.contains([' ', '\'']) {
            write!(f, "'{}'", label.replace('\'', "''"))?;
        } else {
            f.write_str(&label)?;
        }
        if self.value.is_finite() {
            write!(f, "={}{}", self.value, one_line(&self.uom))?;
        } else {
            // No unit: there is no value for it to belong to.
            f.write_str("=U")?;
        }
        let finite = |n: Option<f64>| n.filter(|n| n.is_finite()).map(|n| n.to_string());
        let fields = [
            self.warn.map(|r| r.to_string()),
            self.crit.map(|r| r.to_string()),
            finite(self.min),
            finite(self.max),
        ];
        // Write up to the last field that is set, so there are never trailing `;`.
        let used = fields
            .iter()
            .rposition(Option::is_some)
            .map_or(0, |i| i + 1);
        for field in &fields[..used] {
            write!(f, ";{}", field.as_deref().unwrap_or(""))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metric(label: &str, value: f64) -> Metric {
        Metric::new(label, value).unwrap()
    }

    #[test]
    fn bare_metric_has_no_trailing_semicolons() {
        assert_eq!(metric("load", 5.0).to_string(), "load=5");
    }

    #[test]
    fn all_fields() {
        let mut m = metric("level", -40.0);
        m.uom = "dB".into();
        m.warn = "-30:-5".parse().ok();
        m.crit = "-50:0".parse().ok();
        m.min = Some(-100.0);
        m.max = Some(12.0);
        assert_eq!(m.to_string(), "level=-40dB;-30:-5;-50:0;-100;12");
    }

    #[test]
    fn keeps_empty_fields_before_a_set_one() {
        let mut m = metric("x", 5.0);
        m.crit = "20".parse().ok();
        assert_eq!(m.to_string(), "x=5;;20");
        m.crit = None;
        m.max = Some(1.0);
        assert_eq!(m.to_string(), "x=5;;;;1");
    }

    #[test]
    fn quotes_label_with_space() {
        assert_eq!(metric("Room 1 Mic", 1.0).to_string(), "'Room 1 Mic'=1");
    }

    #[test]
    fn escapes_quote_in_label() {
        assert_eq!(metric("it's", 1.0).to_string(), "'it''s'=1");
    }

    #[test]
    fn rejects_equals_in_label() {
        assert!(Metric::new("a=b", 1.0).is_err());
    }

    #[test]
    fn rejects_empty_label() {
        assert!(Metric::new("", 1.0).is_err());
    }

    #[test]
    fn non_finite_value_is_u() {
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut m = metric("level", value);
            m.uom = "dB".into();
            m.warn = "10".parse().ok();
            assert_eq!(m.to_string(), "level=U;10", "{value}");
        }
    }

    #[test]
    fn non_finite_min_max_are_left_out() {
        let mut m = metric("x", 1.0);
        m.min = Some(f64::NAN);
        m.max = Some(f64::INFINITY);
        assert_eq!(m.to_string(), "x=1");
        m.max = Some(5.0);
        assert_eq!(m.to_string(), "x=1;;;;5");
    }

    #[test]
    fn label_and_uom_cannot_split_the_line() {
        let mut m = metric("in|out\nnext", 1.0);
        m.uom = "d|B".into();
        assert_eq!(m.to_string(), "'in/out next'=1d/B");
    }
}
