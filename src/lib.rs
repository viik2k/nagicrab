//! nagicrab: building blocks for Nagios plugins.

use std::fmt;

mod perfdata;
mod range;
mod status;

pub use range::Range;

#[derive(Debug)]
pub enum Error {
    /// A threshold that is not a valid `[@]start:end` range.
    // Owns a String (not &str) so the error can outlive the input it came from.
    InvalidRange(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::InvalidRange(s) => write!(f, "invalid threshold '{s}'"),
        }
    }
}

impl std::error::Error for Error {}
