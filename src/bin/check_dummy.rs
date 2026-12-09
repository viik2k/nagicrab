//! Test plugin for nagicrab.

use std::process::ExitCode;

use clap::Parser;
use nagicrab::{Metric, Range, Status};

/// Check a value given on the command line against warning and critical ranges.
#[derive(Parser)]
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
    let args = match Args::try_parse() {
        Ok(args) => args,
        // clap reports --help and --version as errors that print to stdout and exit 0.
        Err(e) if !e.use_stderr() => e.exit(),
        // Any other clap error would exit 2, which Nagios reads as CRITICAL.
        Err(e) => {
            // Bound to a variable: `paragraph` borrows from it, so it must stay alive.
            let rendered = e.to_string();
            // First paragraph only (no usage or tips), folded onto one line.
            let paragraph = rendered.split("\n\n").next().unwrap_or_default();
            let summary: Vec<&str> = paragraph.lines().map(str::trim).collect();
            let summary = summary.join(" ");
            return nagicrab::report(Status::Unknown, summary.trim_start_matches("error: "), &[]);
        }
    };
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
