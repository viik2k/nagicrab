//! What a plugin prints: one result on stdout, with an exit code to match, and
//! optional `-v` logging on stderr.

use std::io::{self, Write};
use std::process::ExitCode;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::{Metric, Status};

/// Prints the plugin's output line and returns the exit code that matches it.
pub fn report(status: Status, summary: &str, metrics: &[Metric]) -> ExitCode {
    finish(status, &output(status, summary, metrics, &[]))
}

/// Like [`report`], plus long output: lines after the first, e.g. one per channel.
/// Nagios shows them in the service details. All perfdata stays on the first line.
// `impl AsRef<str>` takes both `&[&str]` and `&[String]`.
pub fn report_long(
    status: Status,
    summary: &str,
    metrics: &[Metric],
    long_output: &[impl AsRef<str>],
) -> ExitCode {
    let lines: Vec<&str> = long_output.iter().map(AsRef::as_ref).collect();
    finish(status, &output(status, summary, metrics, &lines))
}

fn finish(status: Status, output: &str) -> ExitCode {
    match print_once(status, output) {
        Ok(_) => status.into(),
        // A result is already out (a second report, or the timeout won): match its code.
        Err(printed) => printed.into(),
    }
}

/// `STATUS: summary | perfdata`, then the long output lines. No ` | ` without metrics.
pub(crate) fn output(
    status: Status,
    summary: &str,
    metrics: &[Metric],
    long_output: &[&str],
) -> String {
    let mut out = format!("{status}: {}", one_line(summary));
    if !metrics.is_empty() {
        let perfdata: Vec<String> = metrics.iter().map(Metric::to_string).collect();
        out.push_str(" | ");
        out.push_str(&perfdata.join(" "));
    }
    for line in long_output {
        // A line break here only makes another long output line, but `|` would start perfdata.
        out.push('\n');
        out.push_str(&line.replace('|', "/"));
    }
    out
}

/// Text for the first line. Nagios ends the summary at the first `|` (perfdata follows)
/// or line break (long output follows), so `|` becomes `/` and line breaks become spaces.
pub(crate) fn one_line(text: &str) -> String {
    text.replace('|', "/").replace(['\r', '\n'], " ")
}

/// The status of the result already printed, if any. `report`, the panic hook and the
/// timeout thread all print through `print_once`, so a plugin prints one result.
static PRINTED: Mutex<Option<Status>> = Mutex::new(None);

/// Prints `output` as the plugin's result, unless one was printed already.
///
/// `Ok` holds the lock: a caller about to exit keeps it, so no other result can get
/// out first. `Err` is the status of the result printed earlier.
pub(crate) fn print_once(
    status: Status,
    output: &str,
) -> Result<MutexGuard<'static, Option<Status>>, Status> {
    // Nothing below panics, so the lock can't be poisoned; recover anyway rather than rely on it.
    let mut printed = PRINTED.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(earlier) = *printed {
        return Err(earlier);
    }
    // Ignore write errors: there is nowhere to report them, and panicking here would
    // run the panic hook, which waits for this lock.
    let _ = writeln!(io::stdout(), "{output}");
    *printed = Some(status);
    Ok(printed)
}

/// Makes any panic print `UNKNOWN: internal error: <message>` and exit 3, never 101.
pub fn install_panic_hook() {
    // Boxed and 'static: the hook is stored globally and outlives every stack frame.
    std::panic::set_hook(Box::new(|info| {
        let msg = info.payload_as_str().unwrap_or("panic");
        let status = Status::Unknown;
        let line = output(status, &format!("internal error: {msg}"), &[], &[]);
        match print_once(status, &line) {
            // `_held` keeps the lock until the process is gone.
            Ok(_held) => std::process::exit(status as i32),
            // A result is already out: exit with its code so the two agree.
            Err(printed) => std::process::exit(printed as i32),
        }
    }));
}

static VERBOSITY: AtomicU8 = AtomicU8::new(0);

/// Sets how much [`verbose!`](crate::verbose) prints: normally the number of `-v` flags.
pub fn set_verbosity(level: u8) {
    VERBOSITY.store(level, Ordering::Relaxed);
}

/// The level given to [`set_verbosity`], 0 until then.
pub fn verbosity() -> u8 {
    VERBOSITY.load(Ordering::Relaxed)
}

/// `verbose!(level, "format", args...)` prints a line to stderr when the verbosity is at
/// least `level`. Stdout carries only the result, so `-v` never changes what Nagios reads.
#[macro_export]
macro_rules! verbose {
    ($level:expr, $($arg:tt)+) => {
        if $crate::verbosity() >= $level {
            // Not eprintln!: it panics if stderr is closed, and a log line isn't worth that.
            let _ = ::std::io::Write::write_fmt(
                &mut ::std::io::stderr(),
                ::std::format_args!("{}\n", ::std::format_args!($($arg)+)),
            );
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metrics() -> [Metric; 2] {
        [
            Metric::new("a", 1.0).unwrap(),
            Metric::new("b", 2.0).unwrap(),
        ]
    }

    #[test]
    fn line_without_metrics_has_no_pipe() {
        assert_eq!(output(Status::Unknown, "boom", &[], &[]), "UNKNOWN: boom");
    }

    #[test]
    fn line_joins_metrics_with_one_space() {
        assert_eq!(
            output(Status::Ok, "fine", &metrics(), &[]),
            "OK: fine | a=1 b=2"
        );
    }

    #[test]
    fn summary_cannot_split_the_line() {
        assert_eq!(
            output(Status::Critical, "in|out\r\nnext", &[], &[]),
            "CRITICAL: in/out  next"
        );
    }

    #[test]
    fn long_output_follows_the_perfdata() {
        let out = output(
            Status::Warning,
            "1 of 2 low",
            &metrics(),
            &["ch1 ok", "ch2 a|b"],
        );
        assert_eq!(out, "WARNING: 1 of 2 low | a=1 b=2\nch1 ok\nch2 a/b");
    }

    #[test]
    fn verbose_is_quiet_by_default() {
        // Only checks that the macro expands and is gated; stderr isn't captured here.
        assert_eq!(verbosity(), 0);
        crate::verbose!(1, "not printed: {}", 1);
    }
}
