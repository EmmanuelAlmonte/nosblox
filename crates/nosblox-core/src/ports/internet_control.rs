//! Private BO2 controller stdio v1 (BO2Rust 449aafd4). No process is started by
//! this adapter. Its caller must demultiplex stdout before any persistent log
//! and must close the owned child pipes on data errors, expiry or cancellation.

use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read, Write},
    sync::mpsc,
    time::Instant,
};

const SDP_BYTES: usize = 256 * 1024;
const MAX_SEALED_HEX: usize = 2 * (SDP_BYTES + 28);
const MAX_CONTROL_LINE: usize = MAX_SEALED_HEX + 4096;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ControllerSide {
    Authority,
    Guest,
}

/// Sealed signaling only. Deliberately does not implement Debug.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ControllerFrame {
    session: String,
    slot: u8,
    sealed: String,
}

impl ControllerFrame {
    /// Construct the answer record for the guest pipe from a verified relay frame.
    /// The route, not this codec, verifies the host's Nostr identity.
    pub fn for_seat(session: String, slot: u8, sealed: String) -> io::Result<Self> {
        let frame = Self {
            session,
            slot,
            sealed,
        };
        if !frame.valid() {
            return Err(invalid());
        }
        Ok(frame)
    }

    pub fn into_sealed(self) -> String {
        self.sealed
    }

    fn valid(&self) -> bool {
        self.session.len() == 32
            && hex(&self.session)
            && self.slot < 8
            && (58..=MAX_SEALED_HEX).contains(&self.sealed.len())
            && self.sealed.len().is_multiple_of(2)
            && hex(&self.sealed)
    }

    /// The guest accepts raw JSON + newline, never the stdout prefix.
    pub fn write_guest_answer(&self, out: &mut impl Write) -> io::Result<()> {
        serde_json::to_writer(&mut *out, self).map_err(|_| invalid())?;
        out.write_all(b"\n")?;
        out.flush()
    }
}

/// No raw diagnostic or unrecognized line can escape the private reader.
pub enum ControllerOutput {
    OrdinaryOutput,
    AuthorityReady,
    AuthorityInvalid,
    Frame(ControllerFrame),
}

/// Only these child ends may be passed to the existing supervisor's private
/// stdio handoff. In particular, stdout must never point at the role log.
#[cfg(any(unix, windows))]
pub struct ControllerChildStdio {
    stdin: File,
    stdout: File,
}

#[cfg(any(unix, windows))]
impl ControllerChildStdio {
    /// Return parent write/read ends, plus the two child ends to pass exactly
    /// once to the supervisor. Drop the child ends immediately after spawning.
    pub fn anonymous() -> io::Result<(File, File, Self)> {
        let (child_stdin, parent_stdin) = io::pipe()?;
        let (parent_stdout, child_stdout) = io::pipe()?;
        #[cfg(unix)]
        let (parent_stdin, parent_stdout, stdin, stdout) = {
            use std::os::fd::OwnedFd;
            (
                File::from(OwnedFd::from(parent_stdin)),
                File::from(OwnedFd::from(parent_stdout)),
                File::from(OwnedFd::from(child_stdin)),
                File::from(OwnedFd::from(child_stdout)),
            )
        };
        #[cfg(windows)]
        let (parent_stdin, parent_stdout, stdin, stdout) = {
            use std::os::windows::io::OwnedHandle;
            (
                File::from(OwnedHandle::from(parent_stdin)),
                File::from(OwnedHandle::from(parent_stdout)),
                File::from(OwnedHandle::from(child_stdin)),
                File::from(OwnedHandle::from(child_stdout)),
            )
        };
        Ok((parent_stdin, parent_stdout, Self { stdin, stdout }))
    }

    pub fn files<'a>(&'a self, stderr: &'a File) -> [&'a File; 3] {
        [&self.stdin, &self.stdout, stderr]
    }
}

/// Dedicated bounded reply queue. The process owner must close stdin and
/// terminate/reap the child on timeout or cancellation so stdout can reach EOF.
/// A single seat may be outstanding on this reader.
pub struct ControllerReplies(mpsc::Receiver<io::Result<ControllerOutput>>);

impl ControllerReplies {
    pub fn watch(
        stdout: File,
        side: ControllerSide,
        session: String,
        slot: u8,
    ) -> io::Result<Self> {
        let (tx, rx) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("bo2-controller-output".into())
            .spawn(move || {
                let mut reader = BufReader::new(stdout);
                loop {
                    match read_controller_output(&mut reader, side, &session, slot) {
                        Ok(Some(ControllerOutput::OrdinaryOutput)) => {}
                        Ok(Some(response)) => {
                            if tx.send(Ok(response)).is_err() {
                                break;
                            }
                        }
                        Ok(None) => break,
                        Err(error) => {
                            let _ = tx.send(Err(error));
                            break;
                        }
                    }
                }
            })?;
        Ok(Self(rx))
    }

    pub fn recv_until(&self, deadline: Instant) -> io::Result<Option<ControllerOutput>> {
        let timeout = || {
            io::Error::new(
                io::ErrorKind::TimedOut,
                "The BO2 internet controller stopped answering.",
            )
        };
        let wait = deadline.saturating_duration_since(Instant::now());
        if wait.is_zero() {
            return Err(timeout());
        }
        match self.0.recv_timeout(wait) {
            Ok(result) => result.map(Some),
            Err(mpsc::RecvTimeoutError::Disconnected) => Ok(None),
            Err(mpsc::RecvTimeoutError::Timeout) => Err(timeout()),
        }
    }
}

fn hex(value: &str) -> bool {
    value
        .bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "Invalid BO2 internet controller output.",
    )
}

/// Read at most one bounded LF-terminated stdout record for the assigned seat.
/// Never return an unknown line or accept an opposite-direction prefix. On error
/// the caller must stop using this stream; an oversized record can be incomplete.
pub fn read_controller_output(
    reader: &mut impl BufRead,
    side: ControllerSide,
    session: &str,
    slot: u8,
) -> io::Result<Option<ControllerOutput>> {
    let mut line = Vec::new();
    reader
        .take((MAX_CONTROL_LINE + 1) as u64)
        .read_until(b'\n', &mut line)?;
    if line.is_empty() {
        return Ok(None);
    }
    if line.len() > MAX_CONTROL_LINE || line.pop() != Some(b'\n') {
        return Err(invalid());
    }
    if line.last() == Some(&b'\r') {
        line.pop();
    }
    let authority = side == ControllerSide::Authority;
    match line.as_slice() {
        b"INTERNET_CONTROL_READY" if authority => {
            return Ok(Some(ControllerOutput::AuthorityReady));
        }
        b"INTERNET_CONTROL_INVALID" if authority => {
            return Ok(Some(ControllerOutput::AuthorityInvalid));
        }
        _ => {}
    }
    let prefix = if authority {
        b"INTERNET_ANSWER ".as_slice()
    } else {
        b"INTERNET_OFFER ".as_slice()
    };
    let Some(json) = line.strip_prefix(prefix) else {
        return if line.starts_with(b"INTERNET_") {
            Err(invalid())
        } else {
            Ok(Some(ControllerOutput::OrdinaryOutput))
        };
    };
    let frame: ControllerFrame = serde_json::from_slice(json).map_err(|_| invalid())?;
    if frame.session != session || frame.slot != slot || !frame.valid() {
        return Err(invalid());
    }
    Ok(Some(ControllerOutput::Frame(frame)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn private_stdio_routes_only_matching_frames_and_uses_exact_guest_record() {
        let session = "ab".repeat(16);
        let sealed = "ad".repeat(40);
        let ready = b"ordinary output must not escape\r\nINTERNET_CONTROL_READY\r\n";
        let mut stdout = Cursor::new(ready);
        assert!(matches!(
            read_controller_output(&mut stdout, ControllerSide::Authority, &session, 3).unwrap(),
            Some(ControllerOutput::OrdinaryOutput)
        ));
        assert!(matches!(
            read_controller_output(&mut stdout, ControllerSide::Authority, &session, 3).unwrap(),
            Some(ControllerOutput::AuthorityReady)
        ));
        assert!(
            read_controller_output(&mut stdout, ControllerSide::Authority, &session, 3)
                .unwrap()
                .is_none()
        );

        let json = format!(r#"{{"session":"{session}","slot":3,"sealed":"{sealed}"}}"#);
        for (side, prefix) in [
            (ControllerSide::Guest, "INTERNET_OFFER "),
            (ControllerSide::Authority, "INTERNET_ANSWER "),
        ] {
            let line = format!("{prefix}{json}\n");
            let result =
                read_controller_output(&mut Cursor::new(line.as_bytes()), side, &session, 3)
                    .unwrap();
            let Some(ControllerOutput::Frame(frame)) = result else {
                panic!("expected frame");
            };
            let mut guest_input = Vec::new();
            frame.write_guest_answer(&mut guest_input).unwrap();
            assert_eq!(guest_input, format!("{json}\n").as_bytes());
            assert_eq!(frame.into_sealed(), sealed);
            assert!(
                read_controller_output(&mut Cursor::new(line.as_bytes()), side, &session, 2)
                    .is_err()
            );
        }
        let opposite = format!("INTERNET_OFFER {json}\n");
        assert!(
            read_controller_output(
                &mut Cursor::new(opposite.as_bytes()),
                ControllerSide::Authority,
                &session,
                3
            )
            .is_err()
        );
        let injected = format!("INTERNET_OFFER {{\"secret\":\"never-log-this\"}}\n");
        let error = read_controller_output(
            &mut Cursor::new(injected.as_bytes()),
            ControllerSide::Guest,
            &session,
            3,
        )
        .err()
        .unwrap();
        assert_eq!(error.to_string(), "Invalid BO2 internet controller output.");
        let mut oversized = Cursor::new(vec![b'x'; MAX_CONTROL_LINE + 20]);
        assert!(
            read_controller_output(&mut oversized, ControllerSide::Guest, &session, 3).is_err()
        );
        assert_eq!(oversized.position(), (MAX_CONTROL_LINE + 1) as u64);
    }
}
