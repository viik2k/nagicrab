use std::fmt;
use std::process::{self, ExitCode};
use std::str::FromStr;
use std::thread;
use std::time::Duration;

use crate::output::{output, print_once};
use crate::{Error, Status};

/// How long a plugin may run, and the status it reports when time runs out:
/// `-t SECONDS[:STATE]`, as in monitoring-plugins.
///
/// The state defaults to CRITICAL. A device that doesn't answer is a fault in what is
/// being monitored, and the plugin guidelines keep UNKNOWN for bad input and internal
/// errors. `-t 10:UNKNOWN` changes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timeout {
    seconds: u32,
    status: Status,
}

impl Timeout {
    pub fn duration(self) -> Duration {
        Duration::from_secs(self.seconds.into())
    }

    /// Starts the clock on a background thread. If no result is out by then, it prints
    /// `STATUS: timed out after Ns` and exits with that status, whatever the plugin is
    /// blocked on.
    pub fn start(self) {
        thread::spawn(move || {
            thread::sleep(self.duration());
            if let Ok(_held) =
                print_once(self.status, &output(self.status, &self.message(), &[], &[]))
            {
                process::exit(self.status as i32);
            }
            // Otherwise a result is out and the plugin is already exiting with it.
        });
    }

    /// Reports the timeout now. For a socket timeout set from [`duration`](Self::duration),
    /// which can fire a moment before the thread does.
    pub fn report(self) -> ExitCode {
        crate::report(self.status, &self.message(), &[])
    }

    fn message(self) -> String {
        format!("timed out after {}s", self.seconds)
    }
}

/// The `SECONDS:STATE` form it was parsed from, e.g. `10:CRITICAL`.
impl fmt::Display for Timeout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.seconds, self.status)
    }
}

impl FromStr for Timeout {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let (seconds, status) = match s.split_once(':') {
            Some((seconds, state)) => (seconds, parse_status(state)),
            None => (s, Some(Status::Critical)),
        };
        // 0 would time out at once.
        let seconds = seconds.parse().ok().filter(|&n: &u32| n > 0);
        match (seconds, status) {
            (Some(seconds), Some(status)) => Ok(Timeout { seconds, status }),
            _ => Err(Error::InvalidTimeout(s.to_string())),
        }
    }
}

/// A state name in any case (`unknown`, `CRITICAL`), or its exit code (`3`).
fn parse_status(s: &str) -> Option<Status> {
    [
        Status::Ok,
        Status::Warning,
        Status::Critical,
        Status::Unknown,
    ]
    .into_iter()
    .find(|&status| s.eq_ignore_ascii_case(&status.to_string()) || s == (status as u8).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timeout(s: &str) -> Timeout {
        s.parse().unwrap()
    }

    #[test]
    fn seconds_alone_is_critical() {
        assert_eq!(
            timeout("10"),
            Timeout {
                seconds: 10,
                status: Status::Critical
            }
        );
        assert_eq!(timeout("10").duration(), Duration::from_secs(10));
    }

    #[test]
    fn state_by_name_or_code() {
        for s in ["5:UNKNOWN", "5:unknown", "5:3"] {
            assert_eq!(
                timeout(s),
                Timeout {
                    seconds: 5,
                    status: Status::Unknown
                },
                "{s}"
            );
        }
        assert_eq!(timeout("5:ok").status, Status::Ok);
        assert_eq!(timeout("5:Warning").status, Status::Warning);
    }

    #[test]
    fn display_round_trips() {
        assert_eq!(timeout("10").to_string(), "10:CRITICAL");
        assert_eq!(timeout(&timeout("5:3").to_string()), timeout("5:unknown"));
    }

    #[test]
    fn rejects_bad_input() {
        for s in [
            "",
            "0",
            "-1",
            "1.5",
            "abc",
            "10:",
            "10:bogus",
            "10:4",
            ":critical",
        ] {
            assert!(s.parse::<Timeout>().is_err(), "{s:?}");
        }
    }
}
