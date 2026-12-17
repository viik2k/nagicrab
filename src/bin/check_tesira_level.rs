//! Checks a level on a Biamp Tesira over the Tesira Text Protocol (Telnet).

use std::process::ExitCode;

use nagicrab::{Metric, Range, Status, Timeout, verbose};
use tesira_ttp::{Client, Error};

/// Check a level on a Biamp Tesira against warning and critical ranges, in dB. Works for
/// any block with a `level` attribute: a level control's fader, a meter, an input.
#[derive(clap::Parser)]
#[command(name = "check_tesira_level", version)]
struct Args {
    /// Tesira hostname or IP address
    #[arg(short = 'H', long)]
    host: String,
    /// Telnet port
    #[arg(short, long, default_value_t = 23)]
    port: u16,
    /// Instance tag of the block, e.g. "Room 1 Mic"
    #[arg(short, long, value_name = "TAG")]
    instance: String,
    /// Channel; 0 for a ganged block
    #[arg(long, default_value_t = 1)]
    channel: u32,
    /// Warning range, e.g. -30:-5
    #[arg(short, value_name = "RANGE", allow_hyphen_values = true)]
    warning: Option<Range>,
    /// Critical range
    #[arg(short, value_name = "RANGE", allow_hyphen_values = true)]
    critical: Option<Range>,
    /// Perfdata label [default: the instance tag]
    #[arg(long)]
    label: Option<String>,
    /// Seconds to wait for the Tesira, and the state to report after: 10, 10:UNKNOWN
    #[arg(short, long, value_name = "SECONDS[:STATE]", default_value = "10")]
    timeout: Timeout,
    /// Log progress to stderr
    #[arg(short, long, action = clap::ArgAction::Count)]
    verbose: u8,
}

fn main() -> ExitCode {
    nagicrab::install_panic_hook();
    let args: Args = nagicrab::parse_args();
    // Started before connecting, so it also covers the name lookup, which has no timeout.
    args.timeout.start();
    nagicrab::set_verbosity(args.verbose);
    let label = args.label.as_deref().unwrap_or(&args.instance);
    // Made before connecting: a bad label is bad input (UNKNOWN), even if the Tesira is down.
    let mut metric = match Metric::new(label, 0.0) {
        Ok(metric) => metric,
        Err(e) => return nagicrab::report(Status::Unknown, &e.to_string(), &[]),
    };
    let value = match read_level(&args) {
        Ok(value) => value,
        Err(e) => return failure(e, &args),
    };
    metric.value = value;
    metric.uom = "dB".into();
    metric.warn = args.warning;
    metric.crit = args.critical;
    let status = Status::evaluate(value, args.warning, args.critical);
    nagicrab::report(status, &format!("{label} is {value}dB"), &[metric])
}

fn read_level(args: &Args) -> Result<f64, Error> {
    verbose!(1, "connecting to {}:{}", args.host, args.port);
    let mut tesira = Client::connect((args.host.as_str(), args.port), args.timeout.duration())?;
    verbose!(
        1,
        "connected, reading {} level {}",
        args.instance,
        args.channel
    );
    let value = tesira.get_number(&args.instance, "level", &[args.channel])?;
    verbose!(1, "level is {value}");
    Ok(value)
}

/// The Tesira or the network failing is CRITICAL: the plugin guidelines keep UNKNOWN for
/// bad input and the plugin's own faults. A refused command means a wrong instance tag
/// or channel, which is bad input.
fn failure(e: Error, args: &Args) -> ExitCode {
    let status = match e {
        // The socket timed out a moment before the timeout thread fired: report it the same way.
        Error::TimedOut => return args.timeout.report(),
        Error::Io(_) | Error::Closed | Error::Failed(_) => Status::Critical,
        Error::Rejected(_) | Error::Unexpected(_) | Error::InvalidCommand(_) => Status::Unknown,
    };
    nagicrab::report(status, &format!("{}: {e}", args.host), &[])
}
