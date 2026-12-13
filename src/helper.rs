//! The Go helper owns networking; this module owns its process and strict JSON protocol.
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Read},
    net::SocketAddr,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, SyncSender},
    thread,
    time::{Duration, Instant},
};

const STARTUP_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_LINE: u64 = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Host,
    Join,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    Ready(String),
    Error(String),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WireEvent {
    #[serde(rename = "type")]
    kind: String,
    mode: Option<String>,
    invite: Option<String>,
    address: Option<String>,
    code: Option<String>,
    message: Option<String>,
}

fn parse(line: &str, mode: Mode) -> Result<Option<Event>, String> {
    let event: WireEvent = serde_json::from_str(line).map_err(|_| "Invalid helper response")?;
    match event.kind.as_str() {
        "ready" => match mode {
            Mode::Host if event.mode.as_deref() == Some("host") => {
                let invite = event
                    .invite
                    .filter(|s| s.starts_with("mcl1_") && s.len() > 5)
                    .ok_or("Missing invitation in helper response")?;
                Ok(Some(Event::Ready(invite)))
            }
            Mode::Join if event.mode.as_deref() == Some("join") => {
                let address: SocketAddr = event
                    .address
                    .as_deref()
                    .ok_or("Missing join address")?
                    .parse()
                    .map_err(|_| "Invalid join address")?;
                if address.ip() != std::net::Ipv4Addr::LOCALHOST || address.port() == 0 {
                    return Err("Helper join address must be 127.0.0.1 with a nonzero port".into());
                }
                Ok(Some(Event::Ready(address.to_string())))
            }
            _ => Err("Unexpected helper mode".into()),
        },
        // Do not display helper messages: a future helper could include an invitation in them.
        "error" => {
            let _ = event.message;
            let code = event.code.unwrap_or_default();
            let safe = match code.as_str() {
                "invalid_invite" => "Invalid Tailcat invitation",
                "derp_unreachable" => "Cannot reach a Tailcat DERP relay",
                "usage" => "Invalid helper arguments",
                _ => "Tailcat helper failed",
            };
            Ok(Some(Event::Error(safe.into())))
        }
        "stopped" => Err("Tailcat helper stopped".into()),
        _ => Err("Unknown helper response".into()),
    }
}

pub fn platform() -> Result<&'static str, String> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Ok("windows-amd64/mclink-helper.exe"),
        ("windows", "aarch64") => Ok("windows-arm64/mclink-helper.exe"),
        ("macos", "x86_64") => Ok("darwin-amd64/mclink-helper"),
        ("macos", "aarch64") => Ok("darwin-arm64/mclink-helper"),
        ("linux", "x86_64") => Ok("linux-amd64/mclink-helper"),
        ("linux", "aarch64") => Ok("linux-arm64/mclink-helper"),
        _ => Err("Unsupported Tailcat platform".into()),
    }
}

fn verify(root: &Path) -> Result<PathBuf, String> {
    let relative = platform()?;
    let path = root.join("tailcat-for-horizon/native").join(relative);
    let sums: BTreeMap<String, String> = serde_json::from_str(super::checksums::JSON)
        .map_err(|_| "Invalid packaged helper checksums")?;
    let bytes = std::fs::read(&path)
        .map_err(|_| "Install the Tailcat helper beside the mod; see horizon/README.md")?;
    if sums.get(relative) != Some(&format!("{:x}", Sha256::digest(&bytes))) {
        return Err("Tailcat helper checksum mismatch".into());
    }
    Ok(path)
}

/// A session's channels are private to it: late replies cannot affect its replacement.
pub struct Session {
    pub mode: Mode,
    pub events: Receiver<Event>,
    cancel: mpsc::Sender<()>,
}

impl Session {
    #[cfg(test)]
    pub(crate) fn fake(mode: Mode) -> (Self, SyncSender<Event>, Receiver<()>) {
        let (cancel, canceled) = mpsc::channel();
        let (sender, events) = mpsc::sync_channel(8);
        (
            Self {
                mode,
                events,
                cancel,
            },
            sender,
            canceled,
        )
    }

    pub fn start(mode: Mode, argument: String) -> Self {
        let (cancel, canceled) = mpsc::channel();
        let (events, receiver) = mpsc::sync_channel(8);
        let root = std::env::current_dir();
        thread::spawn(move || {
            let result = (|| {
                let root = root.map_err(|_| "Cannot locate the game directory".to_owned())?;
                let executable = verify(&root)?;
                let mut command = Command::new(executable);
                match mode {
                    Mode::Host => {
                        command.args(["host", "--target", &argument]);
                    }
                    Mode::Join => {
                        command.args(["join", "--invite", &argument]);
                    }
                }
                run(command, mode, canceled, &events)
            })();
            if let Err(error) = result {
                let _ = events.try_send(Event::Error(error));
            }
        });
        Self {
            mode,
            events: receiver,
            cancel,
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.cancel.send(());
    }
}

fn run(
    mut command: Command,
    mode: Mode,
    canceled: Receiver<()>,
    output: &SyncSender<Event>,
) -> Result<(), String> {
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let child = command
        .spawn()
        .map_err(|_| "Could not start Tailcat helper")?;
    let mut child = Reap(child);
    let stdout = child.0.stdout.take().ok_or("Missing helper stdout")?;
    let mut stderr = child.0.stderr.take().ok_or("Missing helper stderr")?;
    // Drain without logging token-bearing data or buffering unbounded diagnostics.
    let stderr_thread = thread::spawn(move || {
        let _ = std::io::copy(&mut stderr, &mut std::io::sink());
    });
    let (lines, input) = mpsc::sync_channel(8);
    let reader_thread = thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        loop {
            let mut line = Vec::new();
            let read = reader
                .by_ref()
                .take(MAX_LINE + 1)
                .read_until(b'\n', &mut line);
            let result = match read {
                Ok(0) => Err("Tailcat helper closed its output".into()),
                Ok(n) if n as u64 > MAX_LINE => Err("Oversized helper response".into()),
                Ok(_) => std::str::from_utf8(&line)
                    .map_err(|_| "Invalid helper encoding".into())
                    .and_then(|line| parse(line, mode)),
                Err(_) => Err("Could not read helper output".into()),
            };
            let failed = result.is_err();
            if lines.send(result).is_err() || failed {
                break;
            }
        }
    });
    let started = Instant::now();
    let mut ready = false;
    let result = loop {
        if !matches!(canceled.try_recv(), Err(mpsc::TryRecvError::Empty)) {
            break Ok(());
        }
        if !ready && started.elapsed() >= STARTUP_TIMEOUT {
            break Err("Tailcat startup timed out".into());
        }
        match input.recv_timeout(Duration::from_millis(20)) {
            Ok(Ok(Some(event))) => {
                if matches!(event, Event::Ready(_)) {
                    if ready {
                        break Err("Duplicate helper ready response".into());
                    }
                    ready = true;
                }
                let failed = matches!(event, Event::Error(_));
                if output.try_send(event).is_err() || failed {
                    break Ok(());
                }
            }
            Ok(Ok(None)) => {}
            Ok(Err(error)) => break Err(error),
            Err(mpsc::RecvTimeoutError::Disconnected) => break Err("Tailcat helper stopped".into()),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    };
    // EOF on stdin asks the Go helper to cancel, close streams and shut down.
    drop(child.0.stdin.take());
    let deadline = Instant::now() + Duration::from_secs(3);
    while matches!(child.0.try_wait(), Ok(None)) && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(20));
    }
    let _ = child.0.kill();
    let _ = child.0.wait();
    drop(input); // Also releases a reader blocked on the bounded channel.
    let _ = reader_thread.join();
    let _ = stderr_thread.join();
    result
}

struct Reap(Child);
impl Drop for Reap {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_ready_and_rejects_non_loopback_and_wrong_mode() {
        assert_eq!(
            parse(
                r#"{"type":"ready","mode":"join","address":"127.0.0.1:1234"}"#,
                Mode::Join
            ),
            Ok(Some(Event::Ready("127.0.0.1:1234".into())))
        );
        for address in [
            "0.0.0.0:1234",
            "127.0.0.1:0",
            "example.com:1234",
            "127.0.0.1:99999",
        ] {
            assert!(
                parse(
                    &format!(r#"{{"type":"ready","mode":"join","address":"{address}"}}"#),
                    Mode::Join
                )
                .is_err()
            );
        }
        assert!(
            parse(
                r#"{"type":"ready","mode":"host","invite":"mcl1_abc"}"#,
                Mode::Join
            )
            .is_err()
        );
        assert!(
            parse(
                r#"{"type":"ready","mode":"host","invite":"secret","extra":1}"#,
                Mode::Host
            )
            .is_err()
        );
    }

    #[test]
    fn helper_errors_do_not_expose_secrets() {
        assert_eq!(
            parse(
                r#"{"type":"error","code":"invalid_invite","message":"mcl1_SECRET"}"#,
                Mode::Join
            ),
            Ok(Some(Event::Error("Invalid Tailcat invitation".into())))
        );
    }

    #[test]
    fn real_helper_invalid_invite_and_cancellation() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .find(|path| path.join("helper/go.mod").is_file())
            .expect("Horizon source root");
        let path = root.join("helper/bin").join(platform().unwrap());
        let (cancel, receiver) = mpsc::channel();
        let (send, events) = mpsc::sync_channel(8);
        let mut command = Command::new(&path);
        command.args(["join", "--invite", "not-an-invite"]);
        run(command, Mode::Join, receiver, &send).unwrap();
        assert_eq!(
            events.try_recv().unwrap(),
            Event::Error("Invalid Tailcat invitation".into())
        );
        drop(cancel);
        // An already-canceled session must exit even if the helper has not become ready.
        let (cancel, receiver) = mpsc::channel();
        cancel.send(()).unwrap();
        let mut command = Command::new(path);
        command.args(["host", "--target", "127.0.0.1:25565"]);
        run(command, Mode::Host, receiver, &send).unwrap();
    }
}
