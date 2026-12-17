use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::{Command, Output};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// A fake Tesira on a free port. Like pre-5.1 firmware, it holds the banner until every
/// option it opens with is refused. Then it echoes one command and sends `reply`.
/// The handle returns the command it received.
fn tesira(reply: &'static str) -> (String, JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        // DO terminal type, WILL echo, DO window size.
        stream
            .write_all(&[255, 253, 24, 255, 251, 1, 255, 253, 31])
            .unwrap();
        let mut refusals = [0; 9];
        stream.read_exact(&mut refusals).unwrap();
        // WONT terminal type, DONT echo, WONT window size.
        assert_eq!(refusals, [255, 252, 24, 255, 254, 1, 255, 252, 31]);
        stream
            .write_all(b"\0\r\n\r\nWelcome to the Tesira Text Protocol Server...\r\n")
            .unwrap();
        let mut command = String::new();
        BufReader::new(&stream).read_line(&mut command).unwrap();
        let command = command.trim_end().to_string();
        write!(stream, "{command}\r\n{reply}\r\n").unwrap();
        command
    });
    (port, handle)
}

/// A port that accepts connections and never sends a byte: a wedged-but-pingable box.
fn hung_tesira() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    thread::spawn(move || {
        let _held = listener.accept().unwrap();
        thread::sleep(Duration::from_secs(30));
    });
    port
}

/// A port nothing listens on.
fn closed_port() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port().to_string()
}

fn output(port: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_check_tesira_level"))
        .args(["-H", "127.0.0.1", "-p", port])
        .args(args)
        .output()
        .unwrap()
}

/// Runs the plugin. Returns its exit code and stdout, which must be exactly one line.
fn run(port: &str, args: &[&str]) -> (i32, String) {
    let out = output(port, args);
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert_eq!(stdout.lines().count(), 1, "not one line: {stdout:?}");
    (out.status.code().unwrap(), stdout)
}

#[test]
fn ok_reads_level_of_a_quoted_tag() {
    let (port, tesira) = tesira("+OK \"value\":-40.000000");
    let (code, out) = run(&port, &["-i", "Room 1 Mic", "-w", "-50:-5", "-c", "-60:0"]);
    assert_eq!(tesira.join().unwrap(), "\"Room 1 Mic\" get level 1");
    assert_eq!(code, 0, "{out}");
    assert_eq!(
        out,
        "OK: Room 1 Mic is -40dB | 'Room 1 Mic'=-40dB;-50:-5;-60:0\n"
    );
}

#[test]
fn warning_outside_warn() {
    let (port, _) = tesira("+OK \"value\":-55.500000");
    let (code, out) = run(&port, &["-i", "Level1", "-w", "-50:-5", "-c", "-60:0"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.starts_with("WARNING: Level1 is -55.5dB"), "{out}");
}

#[test]
fn critical_with_channel_label_and_terse_reply() {
    // `SESSION set verbose false` drops the "value": key.
    let (port, tesira) = tesira("+OK -3.000000");
    let args = [
        "-i",
        "Level1",
        "--channel",
        "2",
        "--label",
        "Lectern",
        "-c",
        "~:-6",
    ];
    let (code, out) = run(&port, &args);
    assert_eq!(tesira.join().unwrap(), "Level1 get level 2");
    assert_eq!(code, 2, "{out}");
    assert!(out.contains("Lectern=-3dB;;~:-6"), "{out}");
}

#[test]
fn unknown_tag_is_unknown() {
    let (port, _) =
        tesira("-ERR address not found: {\"deviceId\":0 \"classCode\":0 \"instanceNum\":0}");
    let (code, out) = run(&port, &["-i", "Nope"]);
    assert_eq!(code, 3, "{out}");
    assert!(
        out.starts_with("UNKNOWN: 127.0.0.1: command refused: address not found"),
        "{out}"
    );
}

#[test]
fn non_number_is_unknown() {
    let (port, _) = tesira("+OK \"value\":true");
    let (code, out) = run(&port, &["-i", "Mute1"]);
    assert_eq!(code, 3, "{out}");
    assert!(out.contains("unexpected reply"), "{out}");
}

#[test]
fn cannot_deliver_is_critical() {
    let (port, _) = tesira("-CANNOT_DELIVER");
    let (code, out) = run(&port, &["-i", "Level1"]);
    assert_eq!(code, 2, "{out}");
    assert!(out.contains("CANNOT_DELIVER"), "{out}");
}

#[test]
fn refused_connection_is_critical() {
    let (code, out) = run(&closed_port(), &["-i", "Level1"]);
    assert_eq!(code, 2, "{out}");
    assert!(out.starts_with("CRITICAL: 127.0.0.1: "), "{out}");
}

#[test]
fn hung_device_times_out_critical() {
    let (code, out) = run(&hung_tesira(), &["-i", "Level1", "-t", "1"]);
    assert_eq!(code, 2, "{out}");
    assert_eq!(out, "CRITICAL: timed out after 1s\n");
}

#[test]
fn timeout_state_can_be_unknown() {
    let (code, out) = run(&hung_tesira(), &["-i", "Level1", "-t", "1:UNKNOWN"]);
    assert_eq!(code, 3, "{out}");
    assert_eq!(out, "UNKNOWN: timed out after 1s\n");
}

#[test]
fn bad_label_is_unknown_before_connecting() {
    let (code, out) = run(&closed_port(), &["-i", "Level1", "--label", "a=b"]);
    assert_eq!(code, 3, "{out}");
    assert!(out.contains("invalid perfdata label"), "{out}");
}

#[test]
fn bad_timeout_is_unknown() {
    let (code, out) = run(&closed_port(), &["-i", "Level1", "-t", "0"]);
    assert_eq!(code, 3, "{out}");
    assert!(out.contains("invalid timeout '0'"), "{out}");
}

#[test]
fn missing_instance_is_unknown() {
    let (code, out) = run(&closed_port(), &[]);
    assert_eq!(code, 3, "{out}");
    assert!(out.contains("--instance"), "{out}");
}

#[test]
fn verbose_logs_to_stderr_only() {
    let (port, _) = tesira("+OK \"value\":-40.000000");
    let out = output(&port, &["-i", "Level1", "-v"]);
    let stdout = String::from_utf8(out.stdout).unwrap();
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert_eq!(stdout, "OK: Level1 is -40dB | Level1=-40dB\n");
    assert!(stderr.contains("connecting to 127.0.0.1:"), "{stderr}");
    assert!(stderr.contains("level is -40"), "{stderr}");
}
