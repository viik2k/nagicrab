use std::sync::{Arc, Mutex};
use std::time::Duration;

use tesira_ttp::{Connector, Error};

mod fake_ssh;

const SECOND: Duration = Duration::from_secs(1);

#[test]
fn logs_in_and_reads_a_level() {
    let port = fake_ssh::tesira(&["+OK \"value\":-12.500000"]);
    let log = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&log);
    let mut tesira = Connector::new(SECOND)
        .ssh("default", "default")
        .fingerprint(fake_ssh::FINGERPRINT)
        .trace(move |event| sink.lock().unwrap().push(event.to_string()))
        .connect(("127.0.0.1", port))
        .unwrap();
    assert_eq!(
        tesira.get_number("Room 1 Mic", "level", &[1]).unwrap(),
        -12.5
    );
    let log = log.lock().unwrap();
    assert_eq!(
        log[..],
        [
            format!("connected to 127.0.0.1:{port}"),
            format!("host key {}", fake_ssh::FINGERPRINT),
            "logged in as default".into(),
            "< Welcome to the Tesira Text Protocol Server...".into(),
            "> \"Room 1 Mic\" get level 1".into(),
            "< \"Room 1 Mic\" get level 1".into(),
            "< +OK \"value\":-12.500000".into(),
        ]
    );
}

#[test]
fn any_host_key_without_a_pin() {
    let port = fake_ssh::tesira(&["+OK"]);
    let mut tesira = Connector::new(SECOND)
        .ssh("default", "default")
        .connect(("127.0.0.1", port))
        .unwrap();
    assert_eq!(tesira.command("Level1 set mute 1 true").unwrap(), "");
}

#[test]
fn wrong_password_is_a_login_error() {
    let port = fake_ssh::tesira(&[]);
    let result = Connector::new(SECOND)
        .ssh("default", "nope")
        .connect(("127.0.0.1", port));
    assert!(matches!(result, Err(Error::Login(user)) if user == "default"));
}

#[test]
fn other_host_key_is_refused_before_login() {
    let port = fake_ssh::tesira(&[]);
    let result = Connector::new(SECOND)
        .ssh("default", "default")
        .fingerprint("SHA256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA")
        .connect(("127.0.0.1", port));
    assert!(
        matches!(&result, Err(Error::HostKey(found)) if found == fake_ssh::FINGERPRINT),
        "{:?}",
        result.err()
    );
}
