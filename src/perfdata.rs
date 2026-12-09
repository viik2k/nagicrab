use std::fmt;

use crate::{Error, Range};

/// One perfdata metric: `'label'=value[UOM];warn;crit;min;max`.
#[derive(Debug)]
pub struct Metric {
    /// Private so the `=` check in `new` can't be bypassed.
    label: String,
    pub value: f64,
    /// Unit of measure, e.g. `dB`. Empty for none. Not validated.
    pub uom: String,
    pub warn: Option<Range>,
    pub crit: Option<Range>,
    pub min: Option<f64>,
    pub max: Option<f64>,
}

impl Metric {
    /// A metric with only label and value set. Rejects labels containing `=`.
    // `impl Into<String>` takes a &str or a String; a String moves in without a copy.
    pub fn new(label: impl Into<String>, value: f64) -> Result<Self, Error> {
        let label = label.into();
        if label.contains('=') {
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
        if self.label.contains([' ', '\'']) {
            write!(f, "'{}'", self.label.replace('\'', "''"))?;
        } else {
            f.write_str(&self.label)?;
        }
        write!(f, "={}{}", self.value, self.uom)?;
        let fields = [
            self.warn.map(|r| r.to_string()),
            self.crit.map(|r| r.to_string()),
            self.min.map(|n| n.to_string()),
            self.max.map(|n| n.to_string()),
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
}
