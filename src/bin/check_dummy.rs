//! Test plugin for nagicrab.

use std::process::ExitCode;

use nagicrab::{Metric, Range, Status};

/// Check a value given on the command line against warning and critical ranges.
#[derive(clap::Parser)]
#[command(name = "check_dummy", version)]
struct Args {
    /// Value to check
    #[arg(long, allow_hyphen_values = true)]
    value: String,
    /// Warning range, e.g. 10, 10:20, ~:10, @10:20
    #[arg(short, value_name = "RANGE", allow_hyphen_values = true)]
    warning: Option<Range>,
    /// Critical range
    #[arg(short, value_name = "RANGE", allow_hyphen_values = true)]
    critical: Option<Range>,
    /// Perfdata label
    #[arg(long, default_value = "value")]
    label: String,
    /// Unit of measure for perfdata
    #[arg(long)]
    uom: Option<String>,
}

fn main() -> ExitCode {
    nagicrab::install_panic_hook();
    // A usage error prints UNKNOWN and exits 3; clap alone would exit 2, CRITICAL.
    let args: Args = nagicrab::parse_args();
    run(args).unwrap_or_else(|e| nagicrab::report(Status::Unknown, &e.to_string(), &[]))
}

fn run(args: Args) -> Result<ExitCode, nagicrab::Error> {
    let value = nagicrab::parse_value(&args.value)?;
    let uom = args.uom.unwrap_or_default();
    let summary = format!("{} is {value}{uom}", args.label);
    // Moves label out of args; fine because args is never used as a whole again.
    let mut metric = Metric::new(args.label, value)?;
    metric.uom = uom;
    metric.warn = args.warning;
    metric.crit = args.critical;
    let status = Status::evaluate(value, args.warning, args.critical);
    Ok(nagicrab::report(status, &summary, &[metric]))
}
