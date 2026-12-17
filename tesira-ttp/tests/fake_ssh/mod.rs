//! A fake Tesira serving TTP over SSH, for tests: password login, then a shell that
//! sends the welcome banner, echoes each command line and answers it from a script.
//! Shared with nagicrab's tests/check_tesira_level.rs through `#[path]`.

use std::collections::VecDeque;
use std::net::TcpListener;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use russh::keys::{HashAlg, PrivateKey};
use russh::server::{self, Auth, ChannelOpenHandle, Msg, Session};
use russh::{Channel, ChannelId};

/// A fixed key, so tests can compare fingerprints. Generated for these tests only.
const HOST_KEY: &str = "-----BEGIN OPENSSH PRIVATE KEY-----
b3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAAAMwAAAAtzc2gtZW
QyNTUxOQAAACCIA46WlTfLM2d/ueHgH5Frxm6L7wdUNh85neOD3lFlyQAAAIi4j15QuI9e
UAAAAAtzc2gtZWQyNTUxOQAAACCIA46WlTfLM2d/ueHgH5Frxm6L7wdUNh85neOD3lFlyQ
AAAEAQwNdgUVUVi2Kyfjd3s4qahrwLS+T+ymRei/UYsU9iKYgDjpaVN8szZ3+54eAfkWvG
bovvB1Q2Hzmd44PeUWXJAAAAAAECAwQF
-----END OPENSSH PRIVATE KEY-----
";

/// The SHA-256 fingerprint of the fake's host key.
pub const FINGERPRINT: &str = "SHA256:cmF0Y/vAFNzBxYB3JQ8IMwWH5+l8X7JZ3DV7yP3mlxU";

/// Serves one session on a free port, logging in `default` / `default`, and answers
/// commands with `replies` in order. Returns the port.
pub fn tesira(replies: &[&str]) -> u16 {
    let key = PrivateKey::from_openssh(HOST_KEY).unwrap();
    assert_eq!(
        key.public_key().fingerprint(HashAlg::Sha256).to_string(),
        FINGERPRINT
    );
    let config = Arc::new(server::Config {
        keys: vec![key],
        // russh waits a second before refusing a password by default.
        auth_rejection_time: Duration::ZERO,
        auth_rejection_time_initial: Some(Duration::ZERO),
        ..Default::default()
    });
    let replies: VecDeque<String> = replies.iter().map(|r| r.to_string()).collect();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async move {
            let (stream, _) = listener.accept().unwrap();
            stream.set_nonblocking(true).unwrap();
            let stream = tokio::net::TcpStream::from_std(stream).unwrap();
            let tesira = Tesira {
                replies,
                received: Vec::new(),
            };
            if let Ok(session) = server::run_stream(config, stream, tesira).await {
                let _ = session.await;
            }
        });
    });
    port
}

struct Tesira {
    replies: VecDeque<String>,
    received: Vec<u8>,
}

impl server::Handler for Tesira {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        Ok(if (user, password) == ("default", "default") {
            Auth::Accept
        } else {
            Auth::reject()
        })
    }

    async fn channel_open_session(
        &mut self,
        _channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }

    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)?;
        session.data(
            channel,
            &b"Welcome to the Tesira Text Protocol Server...\r\n"[..],
        )?;
        Ok(())
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.received.extend_from_slice(data);
        while let Some(end) = self.received.iter().position(|&b| b == b'\n') {
            let mut out: Vec<u8> = self.received.drain(..=end).collect();
            let reply = self.replies.pop_front().unwrap_or_default();
            out.extend_from_slice(format!("{reply}\r\n").as_bytes());
            session.data(channel, out)?;
        }
        Ok(())
    }
}
