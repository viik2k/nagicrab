use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::{Command, Output};
use std::thread::{self, JoinHandle};
use std::time::Duration;

#[cfg(feature = "ssh")]
#[path = "../tesira-ttp/tests/fake_ssh/mod.rs"]
mod fake_ssh;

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

/// Runs the plugin against a fake Tesira with `args` and returns its stderr.
fn stderr(args: &[&str]) -> String {
    let (port, _) = tesira("+OK \"value\":-40.000000");
    let out = output(&port, args);
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.starts_with("OK: Level1 is -40dB | "), "{stdout}");
    assert_eq!(stdout.lines().count(), 1, "{stdout}");
    String::from_utf8(out.stderr).unwrap()
}

#[test]
fn quiet_without_v() {
    assert_eq!(stderr(&["-i", "Level1"]), "");
}

#[test]
fn v_logs_the_steps() {
    let log = stderr(&["-i", "Level1", "-v"]);
    assert!(log.contains("connecting to 127.0.0.1:"), "{log}");
    assert!(log.contains("over telnet"), "{log}");
    assert!(log.contains("level is -40"), "{log}");
    assert!(!log.contains("> Level1"), "{log}");
}

#[test]
fn vv_adds_settings_command_and_reply() {
    let log = stderr(&["-i", "Level1", "-vv", "-w", "-50:"]);
    assert!(
        log.contains(
            "instance \"Level1\" channel 1, warning -50:, critical none, timeout 10:CRITICAL"
        ),
        "{log}"
    );
    assert!(log.contains("> Level1 get level 1\n"), "{log}");
    assert!(log.contains("< +OK \"value\":-40.000000\n"), "{log}");
    assert!(!log.contains("refused telnet"), "{log}");
    assert!(!log.contains("Welcome"), "{log}");
}

#[test]
fn vvv_adds_every_line_and_option() {
    let log = stderr(&["-i", "Level1", "-vvv"]);
    assert!(log.contains("connected to 127.0.0.1:"), "{log}");
    assert!(log.contains("refused telnet DO 24\n"), "{log}");
    assert!(log.contains("refused telnet WILL 1\n"), "{log}");
    assert!(
        log.contains("< Welcome to the Tesira Text Protocol Server..."),
        "{log}"
    );
    // The echo of the command, besides the reply.
    assert_eq!(log.matches("< Level1 get level 1\n").count(), 1, "{log}");
}

#[cfg(not(feature = "ssh"))]
#[test]
fn ssh_needs_the_feature() {
    let (code, out) = run(&closed_port(), &["--ssh", "-i", "Level1"]);
    assert_eq!(code, 3, "{out}");
    assert!(out.contains("unexpected argument '--ssh'"), "{out}");
}

/// Over SSH, against the fake from tesira-ttp's tests.
#[cfg(feature = "ssh")]
mod ssh {
    use super::*;

    #[test]
    fn ssh_with_pinned_key() {
        let port = fake_ssh::tesira(&["+OK \"value\":-12.500000"]).to_string();
        let args = [
            "--ssh",
            "-i",
            "Room 1 Mic",
            "--fingerprint",
            fake_ssh::FINGERPRINT,
            "-vv",
        ];
        let out = output(&port, &args);
        let stdout = String::from_utf8(out.stdout).unwrap();
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert_eq!(out.status.code(), Some(0), "{stdout}{stderr}");
        assert_eq!(stdout, "OK: Room 1 Mic is -12.5dB | 'Room 1 Mic'=-12.5dB\n");
        assert!(stderr.contains("over ssh"), "{stderr}");
        assert!(
            stderr.contains(&format!("host key {}\n", fake_ssh::FINGERPRINT)),
            "{stderr}"
        );
        assert!(stderr.contains("logged in as default"), "{stderr}");
    }

    #[test]
    fn ssh_unpinned_key_is_shown_at_vv() {
        let port = fake_ssh::tesira(&["+OK \"value\":0.000000"]).to_string();
        let out = output(&port, &["--ssh", "-i", "Level1", "-vv"]);
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert_eq!(out.status.code(), Some(0), "{stderr}");
        let hint = format!("pin it with --fingerprint {}", fake_ssh::FINGERPRINT);
        assert!(stderr.contains(&hint), "{stderr}");
    }

    #[test]
    fn ssh_wrong_password_is_unknown() {
        let port = fake_ssh::tesira(&[]).to_string();
        let (code, out) = run(&port, &["--ssh", "--password", "nope", "-i", "Level1"]);
        assert_eq!(code, 3, "{out}");
        assert_eq!(
            out,
            "UNKNOWN: 127.0.0.1: login refused for user 'default'\n"
        );
    }

    #[test]
    fn ssh_other_host_key_is_critical() {
        let port = fake_ssh::tesira(&[]).to_string();
        let pin = "SHA256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
        let (code, out) = run(&port, &["--ssh", "--fingerprint", pin, "-i", "Level1"]);
        assert_eq!(code, 2, "{out}");
        assert_eq!(
            out,
            format!(
                "CRITICAL: 127.0.0.1: host key {} is not the pinned one\n",
                fake_ssh::FINGERPRINT
            )
        );
    }

    #[test]
    fn ssh_options_need_ssh() {
        for option in ["--user", "--password", "--fingerprint"] {
            let (code, out) = run(&closed_port(), &["-i", "Level1", option, "x"]);
            assert_eq!(code, 3, "{option}: {out}");
            assert!(out.contains("--ssh"), "{option}: {out}");
        }
    }
}
