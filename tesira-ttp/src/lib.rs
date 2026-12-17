//! A small client for the Biamp Tesira Text Protocol (TTP), over Telnet or SSH.
//!
//! [`Connector::connect`] opens a session. Over Telnet it refuses the option
//! negotiation; over SSH it logs in with a password. Either way it then waits for the
//! welcome banner. [`Client::command`] sends one command at a time and returns its
//! `+OK` reply, skipping the echo of the command and any subscription publishes.
//!
//! Telnet needs no dependencies. SSH is the `ssh` feature, built on russh.
//!
//! ```no_run
//! # use std::time::Duration;
//! use tesira_ttp::{Client, Connector};
//!
//! let timeout = Duration::from_secs(10);
//! let mut tesira = Client::connect(("192.168.1.2", 23), timeout)?;
//! let level = tesira.get_number("Room 1 Mic", "level", &[1])?;
//!
//! // Over SSH, logging every line to stderr.
//! # #[cfg(feature = "ssh")]
//! let mut tesira = Connector::new(timeout)
//!     .ssh("default", "default")
//!     .trace(|event| eprintln!("{event}"))
//!     .connect(("192.168.1.2", 22))?;
//! # Ok::<(), tesira_ttp::Error>(())
//! ```

use std::borrow::Cow;
use std::collections::VecDeque;
use std::fmt::{self, Write as _};
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

#[cfg(feature = "ssh")]
mod ssh;

const WELCOME: &str = "Welcome to the Tesira Text Protocol Server";

#[derive(Debug)]
pub enum Error {
    /// Connecting, reading or writing failed.
    Io(io::Error),
    /// The device didn't answer within the timeout.
    TimedOut,
    /// The device closed the connection.
    Closed,
    /// `-ERR`: the device refused the command, e.g. an unknown instance tag or attribute.
    Rejected(String),
    /// Any other `-` reply, e.g. `-CANNOT_DELIVER`: the device couldn't carry it out.
    Failed(String),
    /// A reply that doesn't fit the command, e.g. text where a number belongs.
    Unexpected(String),
    /// A command this client won't send: a line break in it would send a second one.
    InvalidCommand(String),
    /// SSH: the device refused the user name and password.
    Login(String),
    /// SSH: the device's host key, by this fingerprint, isn't the one pinned.
    HostKey(String),
    /// SSH: any other failure, such as no algorithm in common.
    Ssh(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::TimedOut => f.write_str("timed out"),
            Error::Closed => f.write_str("connection closed by the device"),
            Error::Rejected(msg) => write!(f, "command refused: {msg}"),
            Error::Failed(reply) => write!(f, "command failed: {reply}"),
            Error::Unexpected(reply) => write!(f, "unexpected reply '{reply}'"),
            Error::InvalidCommand(cmd) => write!(f, "invalid command {cmd:?}"),
            Error::Login(user) => write!(f, "login refused for user '{user}'"),
            Error::HostKey(found) => write!(f, "host key {found} is not the pinned one"),
            Error::Ssh(msg) => write!(f, "ssh: {msg}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            // A read timeout shows up as WouldBlock on Unix and TimedOut on Windows.
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => Error::TimedOut,
            _ => Error::Io(e),
        }
    }
}

/// One step of a session, for logging with [`Connector::trace`]. `Display` gives a
/// one-line description.
#[derive(Debug, Clone, Copy)]
pub enum Event<'a> {
    /// The TCP connection is up.
    Connected(SocketAddr),
    /// Telnet: refused an option the device offered (`WILL`) or asked for (`DO`).
    Refused { verb: &'static str, option: u8 },
    /// SSH: the device's host key, as a SHA-256 fingerprint like `ssh-keygen -l` prints.
    HostKey(&'a str),
    /// SSH: logged in as this user.
    LoggedIn(&'a str),
    /// A command sent.
    Sent(&'a str),
    /// The line that answered the command: `+OK ...`, `-ERR ...` or another `-` reply.
    Reply(&'a str),
    /// Any other line: the banner, the echo of a command, a subscription publish.
    Received(&'a str),
}

impl fmt::Display for Event<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Event::Connected(addr) => write!(f, "connected to {addr}"),
            Event::Refused { verb, option } => write!(f, "refused telnet {verb} {option}"),
            Event::HostKey(fingerprint) => write!(f, "host key {fingerprint}"),
            Event::LoggedIn(user) => write!(f, "logged in as {user}"),
            Event::Sent(line) => write!(f, "> {line}"),
            Event::Reply(line) | Event::Received(line) => write!(f, "< {line}"),
        }
    }
}

// Send, so a Client can move to another thread.
type Trace = Box<dyn FnMut(Event<'_>) + Send>;

fn emit(trace: &mut Option<Trace>, event: Event<'_>) {
    if let Some(trace) = trace {
        trace(event);
    }
}

#[cfg(feature = "ssh")]
struct Login {
    user: String,
    password: String,
}

/// Options for opening a session. Telnet unless [`ssh`](Self::ssh) is called.
pub struct Connector {
    timeout: Duration,
    #[cfg(feature = "ssh")]
    login: Option<Login>,
    #[cfg(feature = "ssh")]
    pin: Option<String>,
    trace: Option<Trace>,
}

impl Connector {
    /// `timeout` bounds the connect and every read and write after it, and must not be
    /// zero. Name lookup has no timeout.
    pub fn new(timeout: Duration) -> Self {
        Connector {
            timeout,
            #[cfg(feature = "ssh")]
            login: None,
            #[cfg(feature = "ssh")]
            pin: None,
            trace: None,
        }
    }

    /// Logs in over SSH (normally port 22) instead of Telnet. Without a pinned
    /// [`fingerprint`](Self::fingerprint), any host key is accepted.
    #[cfg(feature = "ssh")]
    pub fn ssh(mut self, user: impl Into<String>, password: impl Into<String>) -> Self {
        self.login = Some(Login {
            user: user.into(),
            password: password.into(),
        });
        self
    }

    /// SSH only: accepts only the host key with this SHA-256 fingerprint, written as
    /// `ssh-keygen -l` prints it (`SHA256:...`; the prefix is optional). Anything else
    /// fails with [`Error::HostKey`] before the password is sent.
    #[cfg(feature = "ssh")]
    pub fn fingerprint(mut self, fingerprint: impl Into<String>) -> Self {
        self.pin = Some(fingerprint.into());
        self
    }

    /// Calls `trace` with each step of the session, from the connection on.
    pub fn trace(mut self, trace: impl FnMut(Event<'_>) + Send + 'static) -> Self {
        self.trace = Some(Box::new(trace));
        self
    }

    /// Connects, negotiates or logs in, and waits for the welcome banner.
    pub fn connect(self, addr: impl ToSocketAddrs) -> Result<Client, Error> {
        let Connector {
            timeout,
            #[cfg(feature = "ssh")]
            login,
            #[cfg(feature = "ssh")]
            pin,
            mut trace,
        } = self;
        let stream = connect(addr, timeout)?;
        emit(&mut trace, Event::Connected(stream.peer_addr()?));
        #[cfg(feature = "ssh")]
        if let Some(login) = login {
            let link = ssh::Link::open(stream, timeout, &login, pin.as_deref(), &mut |event| {
                emit(&mut trace, event)
            })?;
            return Client::start(Link::Ssh(Box::new(link)), trace);
        }
        stream.set_read_timeout(Some(timeout))?;
        stream.set_write_timeout(Some(timeout))?;
        // Commands are single short lines: send each at once.
        stream.set_nodelay(true)?;
        let telnet = Telnet::default();
        Client::start(Link::Telnet { stream, telnet }, trace)
    }
}

/// One TTP session.
pub struct Client {
    link: Link,
    lines: Lines,
    trace: Option<Trace>,
}

enum Link {
    Telnet {
        stream: TcpStream,
        telnet: Telnet,
    },
    #[cfg(feature = "ssh")]
    Ssh(Box<ssh::Link>),
}

impl Client {
    /// Connects over Telnet (normally port 23): `Connector::new(timeout).connect(addr)`.
    pub fn connect(addr: impl ToSocketAddrs, timeout: Duration) -> Result<Client, Error> {
        Connector::new(timeout).connect(addr)
    }

    fn start(link: Link, trace: Option<Trace>) -> Result<Client, Error> {
        let mut client = Client {
            link,
            lines: Lines::default(),
            trace,
        };
        loop {
            let line = client.read_line()?;
            emit(&mut client.trace, Event::Received(&line));
            if line.contains(WELCOME) {
                return Ok(client);
            }
        }
    }

    /// Sends one command and returns its `+OK` reply without the `+OK`: empty for a
    /// `set`, `"value":-10.000000` for a `get` in verbose mode (the default),
    /// `-10.000000` with verbose off.
    pub fn command(&mut self, command: &str) -> Result<String, Error> {
        if command.contains(['\r', '\n']) {
            return Err(Error::InvalidCommand(command.to_string()));
        }
        self.write(format!("{command}\r\n").as_bytes())?;
        emit(&mut self.trace, Event::Sent(command));
        loop {
            let line = self.read_line()?;
            if !line.starts_with("+OK") && !line.starts_with('-') {
                // The echo of the command, or a publish (`! ...`).
                emit(&mut self.trace, Event::Received(&line));
                continue;
            }
            emit(&mut self.trace, Event::Reply(&line));
            return if let Some(reply) = line.strip_prefix("+OK") {
                Ok(reply.trim().to_string())
            } else if let Some(msg) = line.strip_prefix("-ERR") {
                Err(Error::Rejected(msg.trim().to_string()))
            } else {
                Err(Error::Failed(line[1..].to_string()))
            };
        }
    }

    /// `<tag> get <attribute> <indexes...>` for a number, such as a level in dB.
    /// Channels count from 1; a ganged block uses index 0.
    pub fn get_number(
        &mut self,
        tag: &str,
        attribute: &str,
        indexes: &[u32],
    ) -> Result<f64, Error> {
        let mut command = format!("{} get {attribute}", quote(tag));
        for index in indexes {
            // Writing to a String can't fail.
            let _ = write!(command, " {index}");
        }
        let reply = self.command(&command)?;
        let value = reply.strip_prefix("\"value\":").unwrap_or(&reply);
        value.parse().map_err(|_| Error::Unexpected(reply.clone()))
    }

    /// The next non-blank line. Over Telnet, answers any negotiation on the way.
    fn read_line(&mut self) -> Result<String, Error> {
        loop {
            if let Some(line) = self.lines.next() {
                return Ok(line);
            }
            match &mut self.link {
                Link::Telnet { stream, telnet } => {
                    let mut buf = [0; 4096];
                    let n = match stream.read(&mut buf) {
                        Ok(0) => return Err(Error::Closed),
                        Ok(n) => n,
                        Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                        Err(e) => return Err(e.into()),
                    };
                    let (mut data, mut refused) = (Vec::new(), Vec::new());
                    telnet.feed(&buf[..n], &mut data, &mut refused);
                    for (verb, option) in refused {
                        stream.write_all(&refusal(verb, option))?;
                        let verb = if verb == DO { "DO" } else { "WILL" };
                        emit(&mut self.trace, Event::Refused { verb, option });
                    }
                    self.lines.push(&data);
                }
                #[cfg(feature = "ssh")]
                Link::Ssh(link) => {
                    let data = link.read()?;
                    self.lines.push(&data);
                }
            }
        }
    }

    fn write(&mut self, bytes: &[u8]) -> Result<(), Error> {
        match &mut self.link {
            Link::Telnet { stream, .. } => stream.write_all(bytes)?,
            #[cfg(feature = "ssh")]
            Link::Ssh(link) => link.write(bytes)?,
        }
        Ok(())
    }
}

/// Tries each address the name resolves to, like `TcpStream::connect`, but with a timeout.
fn connect(addr: impl ToSocketAddrs, timeout: Duration) -> Result<TcpStream, Error> {
    let mut last = None;
    for addr in addr.to_socket_addrs()? {
        match TcpStream::connect_timeout(&addr, timeout) {
            Ok(stream) => return Ok(stream),
            Err(e) => last = Some(e),
        }
    }
    Err(last.map_or_else(
        || {
            Error::Io(io::Error::new(
                io::ErrorKind::NotFound,
                "no address to connect to",
            ))
        },
        Error::from,
    ))
}

/// An instance tag as a command needs it: in double quotes, with `"` and `\` escaped,
/// when it is empty or has spaces or quotes in it; as is otherwise.
pub fn quote(tag: &str) -> Cow<'_, str> {
    if !tag.is_empty() && !tag.contains(|c: char| c.is_whitespace() || c == '"' || c == '\\') {
        return Cow::Borrowed(tag);
    }
    Cow::Owned(format!(
        "\"{}\"",
        tag.replace('\\', "\\\\").replace('"', "\\\"")
    ))
}

/// Splits received text into lines, dropping blank ones.
#[derive(Default)]
struct Lines {
    partial: Vec<u8>,
    ready: VecDeque<String>,
}

impl Lines {
    fn push(&mut self, data: &[u8]) {
        for &byte in data {
            if byte != b'\n' {
                self.partial.push(byte);
                continue;
            }
            let line = String::from_utf8_lossy(&self.partial);
            // Lines end in CR LF, and the Telnet banner comes after a NUL.
            let line = line.trim_matches(|c: char| c == '\0' || c.is_whitespace());
            if !line.is_empty() {
                self.ready.push_back(line.to_string());
            }
            self.partial.clear();
        }
    }

    fn next(&mut self) -> Option<String> {
        self.ready.pop_front()
    }
}

const IAC: u8 = 255;
const DONT: u8 = 254;
const DO: u8 = 253;
const WONT: u8 = 252;
const WILL: u8 = 251;
const SB: u8 = 250;
const SE: u8 = 240;

/// The answer to an option request: WILL gets DONT, DO gets WONT.
fn refusal(verb: u8, option: u8) -> [u8; 3] {
    [IAC, if verb == DO { WONT } else { DONT }, option]
}

/// Strips Telnet commands from the data and collects the options to refuse. The state
/// lives across reads, so a sequence split between two reads still parses.
#[derive(Default)]
struct Telnet {
    state: State,
}

#[derive(Default, Clone, Copy)]
enum State {
    #[default]
    Data,
    /// After IAC.
    Command,
    /// After IAC and WILL, WONT, DO or DONT: the option byte comes next.
    Option(u8),
    /// Inside a subnegotiation, which runs to IAC SE.
    Sub,
    SubIac,
}

impl Telnet {
    /// Appends the text in `input` to `data`, and each WILL or DO to `refused` as
    /// (verb, option). WONT and DONT need no answer.
    fn feed(&mut self, input: &[u8], data: &mut Vec<u8>, refused: &mut Vec<(u8, u8)>) {
        for &byte in input {
            self.state = match (self.state, byte) {
                (State::Data, IAC) => State::Command,
                (State::Data, _) => {
                    data.push(byte);
                    State::Data
                }
                // IAC IAC is a literal 255.
                (State::Command, IAC) => {
                    data.push(IAC);
                    State::Data
                }
                (State::Command, WILL..=DONT) => State::Option(byte),
                (State::Command, SB) => State::Sub,
                // A two-byte command such as NOP or GA.
                (State::Command, _) => State::Data,
                (State::Option(verb), option) => {
                    if verb == WILL || verb == DO {
                        refused.push((verb, option));
                    }
                    State::Data
                }
                (State::Sub, IAC) => State::SubIac,
                (State::Sub, _) => State::Sub,
                (State::SubIac, SE) => State::Data,
                (State::SubIac, _) => State::Sub,
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};
    use std::thread;

    /// Feeds `chunks` through Telnet and Lines one at a time, as separate reads.
    /// Returns the lines and the refusals as bytes.
    fn feed(chunks: &[&[u8]]) -> (Vec<String>, Vec<u8>) {
        let (mut telnet, mut lines, mut refusals) =
            (Telnet::default(), Lines::default(), Vec::new());
        for chunk in chunks {
            let (mut data, mut refused) = (Vec::new(), Vec::new());
            telnet.feed(chunk, &mut data, &mut refused);
            lines.push(&data);
            refusals.extend(
                refused
                    .into_iter()
                    .flat_map(|(verb, option)| refusal(verb, option)),
            );
        }
        (lines.ready.into(), refusals)
    }

    #[test]
    fn refuses_will_and_do() {
        let (lines, refusals) = feed(&[&[IAC, DO, 24, IAC, WILL, 1, IAC, WONT, 3, IAC, DONT, 5]]);
        assert!(lines.is_empty());
        assert_eq!(refusals, [IAC, WONT, 24, IAC, DONT, 1]);
    }

    #[test]
    fn sequence_split_across_reads() {
        let (lines, refusals) = feed(&[b"+O", &[b'K', IAC], &[DO], &[31, b'\r', b'\n']]);
        assert_eq!(lines, ["+OK"]);
        assert_eq!(refusals, [IAC, WONT, 31]);
    }

    #[test]
    fn skips_subnegotiation_and_two_byte_commands() {
        let (lines, _) = feed(&[&[
            b'a', IAC, SB, 24, 1, IAC, IAC, IAC, SE, b'b', IAC, 241, b'c', b'\n',
        ]]);
        assert_eq!(lines, ["abc"]);
    }

    #[test]
    fn iac_iac_is_a_literal_byte() {
        let (lines, _) = feed(&[&[b'x', IAC, IAC, b'\n']]);
        assert_eq!(lines, ["x\u{FFFD}"]);
    }

    #[test]
    fn drops_blank_lines_and_the_banner_nul() {
        let (lines, _) = feed(&[b"\0\r\n\r\nWelcome to the Tesira Text Protocol Server...\r\n"]);
        assert_eq!(lines, ["Welcome to the Tesira Text Protocol Server..."]);
    }

    #[test]
    fn quotes_only_when_needed() {
        assert_eq!(quote("Level1"), "Level1");
        assert_eq!(quote("Room 1 Mic"), "\"Room 1 Mic\"");
        assert_eq!(quote(r#"a"b\c"#), r#""a\"b\\c""#);
        assert_eq!(quote(""), "\"\"");
    }

    /// A fake Tesira on a free port. It sends `opening`, then answers each received line
    /// with its echo and the next of `replies`, then closes.
    fn tesira(opening: &'static [u8], replies: &'static [&'static str]) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.write_all(opening).unwrap();
            let mut received = Vec::new();
            let mut replies = replies.iter();
            // Bytes left of a refusal (IAC WONT/DONT option), which may span reads.
            let mut skip = 0;
            let mut buf = [0; 1024];
            while let Ok(n @ 1..) = stream.read(&mut buf) {
                for &byte in &buf[..n] {
                    match (skip, byte) {
                        (0, IAC) => skip = 2,
                        (0, _) => received.push(byte),
                        _ => skip -= 1,
                    }
                }
                while let Some(end) = received.iter().position(|&b| b == b'\n') {
                    let line: Vec<u8> = received.drain(..=end).collect();
                    let Some(reply) = replies.next() else { return };
                    stream.write_all(&line).unwrap();
                    stream.write_all(format!("{reply}\r\n").as_bytes()).unwrap();
                }
            }
        });
        port
    }

    const OPENING: &[u8] =
        b"\xff\xfd\x18\xff\xfb\x01\0\r\n\r\nWelcome to the Tesira Text Protocol Server...\r\n";
    const SECOND: Duration = Duration::from_secs(1);

    fn client(replies: &'static [&'static str]) -> Client {
        Client::connect(("127.0.0.1", tesira(OPENING, replies)), SECOND).unwrap()
    }

    #[test]
    fn get_number_in_both_verbose_modes() {
        let mut tesira = client(&["+OK \"value\":-10.000000", "+OK -3.500000"]);
        assert_eq!(tesira.get_number("Level1", "level", &[1]).unwrap(), -10.0);
        assert_eq!(tesira.get_number("Level1", "level", &[2]).unwrap(), -3.5);
    }

    #[test]
    fn skips_publishes() {
        let mut tesira = client(&["! \"publishToken\":\"x\" \"value\":1\r\n+OK"]);
        assert_eq!(tesira.command("Level1 set mute 1 true").unwrap(), "");
    }

    #[test]
    fn error_replies() {
        let mut tesira = client(&[
            "-ERR address not found",
            "-CANNOT_DELIVER",
            "+OK \"value\":true",
        ]);
        assert!(
            matches!(tesira.command("x get level 1"), Err(Error::Rejected(m)) if m == "address not found")
        );
        assert!(
            matches!(tesira.command("y get level 1"), Err(Error::Failed(m)) if m == "CANNOT_DELIVER")
        );
        assert!(matches!(
            tesira.get_number("z", "mute", &[1]),
            Err(Error::Unexpected(_))
        ));
        assert!(matches!(
            tesira.command("a\nb"),
            Err(Error::InvalidCommand(_))
        ));
    }

    #[test]
    fn closed_and_silent_devices() {
        let mut closing = client(&[]);
        assert!(matches!(
            closing.command("Level1 get level 1"),
            Err(Error::Closed)
        ));
        // Accepts the connection, never sends the banner.
        let silent = tesira(b"", &[]);
        assert!(matches!(
            Client::connect(("127.0.0.1", silent), SECOND),
            Err(Error::TimedOut)
        ));
    }

    #[test]
    fn trace_reports_every_step() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&log);
        let port = tesira(
            OPENING,
            &["! \"publishToken\":\"x\" \"value\":1\r\n+OK -1.000000"],
        );
        let mut tesira = Connector::new(SECOND)
            .trace(move |event| sink.lock().unwrap().push(event.to_string()))
            .connect(("127.0.0.1", port))
            .unwrap();
        tesira.get_number("Level1", "level", &[1]).unwrap();
        let log = log.lock().unwrap();
        assert_eq!(
            log[..],
            [
                format!("connected to 127.0.0.1:{port}"),
                "refused telnet DO 24".into(),
                "refused telnet WILL 1".into(),
                "< Welcome to the Tesira Text Protocol Server...".into(),
                "> Level1 get level 1".into(),
                "< Level1 get level 1".into(),
                "< ! \"publishToken\":\"x\" \"value\":1".into(),
                "< +OK -1.000000".into(),
            ]
        );
    }
}
