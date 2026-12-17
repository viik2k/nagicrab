//! A small client for the Biamp Tesira Text Protocol (TTP) over Telnet. No dependencies.
//!
//! [`Client::connect`] refuses the Telnet option negotiation and waits for the welcome
//! banner. [`Client::command`] then sends one command at a time and returns its `+OK`
//! reply, skipping the echo of the command and any subscription publishes.
//!
//! ```no_run
//! # use std::time::Duration;
//! let mut tesira = tesira_ttp::Client::connect(("192.168.1.2", 23), Duration::from_secs(10))?;
//! let level = tesira.get_number("Room 1 Mic", "level", &[1])?;
//! # Ok::<(), tesira_ttp::Error>(())
//! ```

use std::borrow::Cow;
use std::collections::VecDeque;
use std::fmt::{self, Write as _};
use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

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

/// One TTP session over Telnet.
pub struct Client {
    stream: TcpStream,
    telnet: Telnet,
    /// Lines received but not yet read.
    lines: VecDeque<String>,
}

impl Client {
    /// Connects to a Tesira's Telnet port (normally 23), refuses its option negotiation
    /// and waits for the welcome banner. `timeout` bounds the connect and every read and
    /// write after it; it must not be zero. Name lookup has no timeout.
    pub fn connect(addr: impl ToSocketAddrs, timeout: Duration) -> Result<Client, Error> {
        let stream = connect(addr, timeout)?;
        stream.set_read_timeout(Some(timeout))?;
        stream.set_write_timeout(Some(timeout))?;
        // Commands are single short lines: send each at once.
        stream.set_nodelay(true)?;
        let mut client = Client {
            stream,
            telnet: Telnet::default(),
            lines: VecDeque::new(),
        };
        while !client.read_line()?.contains(WELCOME) {}
        Ok(client)
    }

    /// Sends one command and returns its `+OK` reply without the `+OK`: empty for a
    /// `set`, `"value":-10.000000` for a `get` in verbose mode (the default),
    /// `-10.000000` with verbose off.
    pub fn command(&mut self, command: &str) -> Result<String, Error> {
        if command.contains(['\r', '\n']) {
            return Err(Error::InvalidCommand(command.to_string()));
        }
        self.stream.write_all(format!("{command}\r\n").as_bytes())?;
        loop {
            let line = self.read_line()?;
            if let Some(reply) = line.strip_prefix("+OK") {
                return Ok(reply.trim().to_string());
            }
            if let Some(msg) = line.strip_prefix("-ERR") {
                return Err(Error::Rejected(msg.trim().to_string()));
            }
            if let Some(reply) = line.strip_prefix('-') {
                return Err(Error::Failed(reply.to_string()));
            }
            // Anything else is the echo of the command or a publish (`! ...`).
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

    /// The next non-blank line, answering any Telnet negotiation on the way.
    fn read_line(&mut self) -> Result<String, Error> {
        let mut buf = [0; 4096];
        loop {
            if let Some(line) = self.lines.pop_front() {
                return Ok(line);
            }
            let n = match self.stream.read(&mut buf) {
                Ok(0) => return Err(Error::Closed),
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e.into()),
            };
            let mut refusals = Vec::new();
            self.telnet.feed(&buf[..n], &mut self.lines, &mut refusals);
            self.stream.write_all(&refusals)?;
        }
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

const IAC: u8 = 255;
const DONT: u8 = 254;
const DO: u8 = 253;
const WONT: u8 = 252;
const WILL: u8 = 251;
const SB: u8 = 250;
const SE: u8 = 240;

/// Splits Telnet data into lines and refuses every option the server offers or asks for.
/// The state lives across reads, so a sequence split between two reads still parses.
#[derive(Default)]
struct Telnet {
    state: State,
    line: Vec<u8>,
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
    fn feed(&mut self, data: &[u8], lines: &mut VecDeque<String>, refusals: &mut Vec<u8>) {
        for &byte in data {
            self.state = match (self.state, byte) {
                (State::Data, IAC) => State::Command,
                (State::Data, b'\n') => {
                    let line = String::from_utf8_lossy(&self.line);
                    // Lines end in CR LF, and the banner comes after a NUL.
                    let line = line.trim_matches(|c: char| c == '\0' || c.is_whitespace());
                    if !line.is_empty() {
                        lines.push_back(line.to_string());
                    }
                    self.line.clear();
                    State::Data
                }
                (State::Data, _) => {
                    self.line.push(byte);
                    State::Data
                }
                // IAC IAC is a literal 255.
                (State::Command, IAC) => {
                    self.line.push(IAC);
                    State::Data
                }
                (State::Command, WILL..=DONT) => State::Option(byte),
                (State::Command, SB) => State::Sub,
                // A two-byte command such as NOP or GA.
                (State::Command, _) => State::Data,
                (State::Option(verb), option) => {
                    // WILL gets DONT, DO gets WONT. WONT and DONT need no answer.
                    match verb {
                        WILL => refusals.extend([IAC, DONT, option]),
                        DO => refusals.extend([IAC, WONT, option]),
                        _ => {}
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
    use std::thread;

    /// Feeds `chunks` one at a time, as separate reads. Returns the lines and the refusals.
    fn feed(chunks: &[&[u8]]) -> (Vec<String>, Vec<u8>) {
        let mut telnet = Telnet::default();
        let (mut lines, mut refusals) = (VecDeque::new(), Vec::new());
        for chunk in chunks {
            telnet.feed(chunk, &mut lines, &mut refusals);
        }
        (lines.into(), refusals)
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
}
