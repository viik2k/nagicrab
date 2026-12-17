//! TTP over SSH: password login and a shell channel, with a blocking interface over
//! russh's async one.

use std::future::Future;
use std::net::TcpStream;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use russh::client::{self, Handle, Msg};
use russh::keys::{HashAlg, PublicKeyOrCertificate};
use russh::{Channel, ChannelMsg};
use tokio::runtime::Runtime;

use crate::{Error, Event, Login};

pub(crate) struct Link {
    runtime: Runtime,
    // Never read, but dropping it would end the session.
    _session: Handle<Verifier>,
    channel: Channel<Msg>,
    timeout: Duration,
}

impl Link {
    /// Runs the SSH handshake on `stream`, checks the host key against `pin`, logs in
    /// and opens a shell. Each step gets `timeout`.
    pub(crate) fn open(
        stream: TcpStream,
        timeout: Duration,
        login: &Login,
        pin: Option<&str>,
        trace: &mut dyn FnMut(Event<'_>),
    ) -> Result<Link, Error> {
        // One thread is enough: the client waits for one thing at a time, and nothing
        // needs to run between calls.
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .enable_time()
            .build()?;
        stream.set_nonblocking(true)?;
        stream.set_nodelay(true)?;
        let stream = {
            // from_std needs a runtime to register the socket with.
            let _entered = runtime.enter();
            tokio::net::TcpStream::from_std(stream)?
        };
        let seen = Arc::new(Mutex::new(None));
        let verifier = Verifier {
            pin: pin.map(str::to_string),
            seen: Arc::clone(&seen),
        };
        let config = Arc::new(client::Config::default());
        let handshake = block(
            &runtime,
            timeout,
            client::connect_stream(config, stream, verifier),
        );
        let fingerprint = seen.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(fingerprint) = &fingerprint {
            trace(Event::HostKey(fingerprint));
        }
        let mut session = handshake.map_err(|e| match e {
            russh::Error::UnknownKey => Error::HostKey(fingerprint.unwrap_or_default()),
            e => error(e),
        })?;

        let auth = block(
            &runtime,
            timeout,
            session.authenticate_password(&login.user, &login.password),
        )
        .map_err(error)?;
        if !auth.success() {
            return Err(Error::Login(login.user.clone()));
        }
        trace(Event::LoggedIn(&login.user));

        let channel = block(&runtime, timeout, session.channel_open_session()).map_err(error)?;
        // A terminal, as PuTTY and paramiko's invoke_shell ask for, wide enough that no
        // reply wraps. No reply wanted: a device that has no use for one may refuse it.
        block(
            &runtime,
            timeout,
            channel.request_pty(false, "dumb", 1000, 24, 0, 0, &[]),
        )
        .map_err(error)?;
        // The only request that wants a reply, so a Failure in `read` means this one.
        block(&runtime, timeout, channel.request_shell(true)).map_err(error)?;
        Ok(Link {
            runtime,
            _session: session,
            channel,
            timeout,
        })
    }

    /// The next chunk of text from the shell.
    pub(crate) fn read(&mut self) -> Result<Vec<u8>, Error> {
        loop {
            let (timeout, channel) = (self.timeout, &mut self.channel);
            // Inside the async block: a timer can only be made within the runtime.
            let msg = self
                .runtime
                .block_on(async { tokio::time::timeout(timeout, channel.wait()).await })
                .map_err(|_| Error::TimedOut)?;
            match msg {
                Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. }) => {
                    return Ok(data.to_vec());
                }
                Some(ChannelMsg::Failure) => {
                    return Err(Error::Ssh("the device refused a shell".into()));
                }
                Some(ChannelMsg::Eof | ChannelMsg::Close) | None => return Err(Error::Closed),
                // Window adjustments, the shell request's Success, and the like.
                Some(_) => {}
            }
        }
    }

    pub(crate) fn write(&mut self, bytes: &[u8]) -> Result<(), Error> {
        block(&self.runtime, self.timeout, self.channel.data(bytes)).map_err(error)
    }
}

/// Runs `future` to completion on `runtime`, or fails once `timeout` has passed.
fn block<T>(
    runtime: &Runtime,
    timeout: Duration,
    future: impl Future<Output = Result<T, russh::Error>>,
) -> Result<T, russh::Error> {
    // Inside the async block: a timer can only be made within the runtime.
    runtime
        .block_on(async { tokio::time::timeout(timeout, future).await })
        .unwrap_or_else(|elapsed| Err(elapsed.into()))
}

fn error(e: russh::Error) -> Error {
    match e {
        russh::Error::Elapsed(_)
        | russh::Error::ConnectionTimeout
        | russh::Error::InactivityTimeout
        | russh::Error::KeepaliveTimeout => Error::TimedOut,
        russh::Error::IO(e) => e.into(),
        russh::Error::Disconnect | russh::Error::HUP => Error::Closed,
        e => Error::Ssh(e.to_string()),
    }
}

/// Accepts the host key if it matches the pin, or any key when there is none, and
/// records its fingerprint for the caller.
struct Verifier {
    pin: Option<String>,
    seen: Arc<Mutex<Option<String>>>,
}

impl client::Handler for Verifier {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let data = match key {
            PublicKeyOrCertificate::PublicKey { key, .. } => key.key_data(),
            PublicKeyOrCertificate::Certificate(certificate) => certificate.public_key(),
        };
        let fingerprint = data.fingerprint(HashAlg::Sha256).to_string();
        let accepted = self
            .pin
            .as_deref()
            .is_none_or(|pin| same_fingerprint(pin, &fingerprint));
        *self.seen.lock().unwrap_or_else(PoisonError::into_inner) = Some(fingerprint);
        Ok(accepted)
    }
}

/// Compares `SHA256:...` fingerprints, with or without the prefix.
fn same_fingerprint(pin: &str, fingerprint: &str) -> bool {
    let bare = |s: &str| {
        s.trim()
            .strip_prefix("SHA256:")
            .unwrap_or(s.trim())
            .to_string()
    };
    bare(pin) == bare(fingerprint)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprint_prefix_is_optional() {
        let fp = "SHA256:cmF0Y/vAFNzBxYB3JQ8IMwWH5+l8X7JZ3DV7yP3mlxU";
        assert!(same_fingerprint(fp, fp));
        assert!(same_fingerprint(
            " cmF0Y/vAFNzBxYB3JQ8IMwWH5+l8X7JZ3DV7yP3mlxU",
            fp
        ));
        assert!(!same_fingerprint("SHA256:cmF0Y", fp));
    }
}
