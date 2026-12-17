//! Checks a level on a Biamp Tesira over the Tesira Text Protocol, by Telnet, or by SSH
//! in a build with the `ssh` feature.

use std::process::ExitCode;

use nagicrab::{Metric, Range, Status, Timeout, verbose};
use tesira_ttp::{Connector, Error, Event};

/// Check a level on a Biamp Tesira against warning and critical ranges, in dB. Works for
/// any block with a `level` attribute: a level control's fader, a meter, an input.
#[derive(clap::Parser)]
#[command(name = "check_tesira_level", version)]
struct Args {
    /// Tesira hostname or IP address
    #[arg(short = 'H', long)]
    host: String,
    /// Port [default: 23 for Telnet, 22 for SSH]
    #[arg(short, long)]
    port: Option<u16>,
    /// Connect over SSH instead of Telnet
    #[cfg(feature = "ssh")]
    #[arg(long)]
    ssh: bool,
    /// SSH user
    #[cfg(feature = "ssh")]
    #[arg(long, default_value = "default", requires = "ssh")]
    user: String,
    /// SSH password. Visible in process listings: keep it in a $USERn$ macro
    #[cfg(feature = "ssh")]
    #[arg(long, default_value = "default", requires = "ssh")]
    password: String,
    /// The only SSH host key to accept, as `ssh-keygen -l` prints it: SHA256:...
    #[cfg(feature = "ssh")]
    #[arg(long, value_name = "SHA256", requires = "ssh")]
    fingerprint: Option<String>,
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
    /// Log to stderr: -v steps, -vv settings and the command and reply, -vvv every line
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
    let (connector, transport, port) = connector(args);
    let port = args.port.unwrap_or(port);
    let range = |r: Option<Range>| r.map_or("none".to_string(), |r| r.to_string());
    verbose!(
        2,
        "instance {:?} channel {}, warning {}, critical {}, timeout {}",
        args.instance,
        args.channel,
        range(args.warning),
        range(args.critical),
        args.timeout
    );
    verbose!(1, "connecting to {}:{port} over {transport}", args.host);
    let mut tesira = connector.connect((args.host.as_str(), port))?;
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

/// The Telnet connector, or with --ssh the SSH one, with the transport's name and
/// default port.
fn connector(args: &Args) -> (Connector, &'static str, u16) {
    let connector = Connector::new(args.timeout.duration());
    #[cfg(feature = "ssh")]
    if args.ssh {
        let pinned = args.fingerprint.is_some();
        let mut connector = connector
            .ssh(&args.user, &args.password)
            .trace(move |event| trace(event, pinned));
        if let Some(fingerprint) = &args.fingerprint {
            connector = connector.fingerprint(fingerprint);
        }
        return (connector, "ssh", 22);
    }
    (connector.trace(|event| trace(event, false)), "telnet", 23)
}

/// -vv shows the SSH host key, the login, the command and its reply; -vvv every line
/// and Telnet option besides.
fn trace(event: Event<'_>, pinned: bool) {
    match event {
        Event::HostKey(fingerprint) if !pinned => {
            verbose!(
                2,
                "host key {fingerprint}, unchecked: pin it with --fingerprint {fingerprint}"
            );
        }
        Event::HostKey(_) | Event::LoggedIn(_) | Event::Sent(_) | Event::Reply(_) => {
            verbose!(2, "{event}");
        }
        Event::Connected(_) | Event::Refused { .. } | Event::Received(_) => verbose!(3, "{event}"),
    }
}

/// The Tesira or the network failing is CRITICAL: the plugin guidelines keep UNKNOWN for
/// bad input and the plugin's own faults. A refused command (wrong instance tag or
/// channel) or a refused login is bad input. A host key other than the pinned one is
/// CRITICAL: the device was swapped, or something is in the way.
fn failure(e: Error, args: &Args) -> ExitCode {
    let status = match e {
        // The socket timed out a moment before the timeout thread fired: report it the same way.
        Error::TimedOut => return args.timeout.report(),
        Error::Io(_) | Error::Closed | Error::Failed(_) | Error::HostKey(_) | Error::Ssh(_) => {
            Status::Critical
        }
        Error::Rejected(_) | Error::Unexpected(_) | Error::InvalidCommand(_) | Error::Login(_) => {
            Status::Unknown
        }
    };
    nagicrab::report(status, &format!("{}: {e}", args.host), &[])
}
