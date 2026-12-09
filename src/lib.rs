//! nagicrab: building blocks for Nagios plugins.

use std::fmt;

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
    /// A perfdata label containing `=`.
    InvalidLabel(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::InvalidRange(s) => write!(f, "invalid threshold '{s}'"),
            Error::InvalidLabel(s) => write!(f, "invalid perfdata label '{s}'"),
        }
    }
}

impl std::error::Error for Error {}
