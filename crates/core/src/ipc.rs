//! Pure-`std` single-instance IPC over Unix domain sockets or loopback TCP.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

const IPC_TIMEOUT: Duration = Duration::from_millis(500);

/// Commands sent from a secondary CLI invocation to the running resident instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IpcCommand {
    Capture,
    Full,
    Quit,
    Ping,
}

/// Response returned by the resident instance for an `IpcCommand`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IpcResponse {
    Ok,
    Pong,
    Err(String),
}

pub fn encode_command(cmd: IpcCommand) -> &'static str {
    match cmd {
        IpcCommand::Capture => "CAPTURE\n",
        IpcCommand::Full => "FULL\n",
        IpcCommand::Quit => "QUIT\n",
        IpcCommand::Ping => "PING\n",
    }
}

pub fn decode_command(line: &str) -> Result<IpcCommand, String> {
    match line.trim() {
        "CAPTURE" => Ok(IpcCommand::Capture),
        "FULL" => Ok(IpcCommand::Full),
        "QUIT" => Ok(IpcCommand::Quit),
        "PING" => Ok(IpcCommand::Ping),
        other => Err(format!("unknown ipc command: {other}")),
    }
}

pub fn encode_response(resp: &IpcResponse) -> String {
    match resp {
        IpcResponse::Ok => "OK\n".into(),
        IpcResponse::Pong => "PONG\n".into(),
        IpcResponse::Err(msg) => {
            let clean = msg.replace(['\r', '\n'], " ");
            format!("ERR:{clean}\n")
        }
    }
}

pub fn decode_response(line: &str) -> Result<IpcResponse, String> {
    let trimmed = line.trim();
    if trimmed == "OK" {
        Ok(IpcResponse::Ok)
    } else if trimmed == "PONG" {
        Ok(IpcResponse::Pong)
    } else if let Some(msg) = trimmed.strip_prefix("ERR:") {
        Ok(IpcResponse::Err(msg.to_string()))
    } else {
        Err(format!("unknown ipc response: {trimmed}"))
    }
}

#[cfg(unix)]
pub fn ipc_endpoint_path() -> PathBuf {
    let uid = std::env::var("UID").ok().filter(|s| !s.is_empty());
    if let Some(uid) = uid {
        let runtime_dir = PathBuf::from(format!("/run/user/{uid}"));
        if runtime_dir.is_dir() {
            return runtime_dir.join("flashshot.sock");
        }
        return PathBuf::from(format!("/tmp/flashshot-{uid}.sock"));
    }
    PathBuf::from("/tmp/flashshot.sock")
}

#[cfg(windows)]
pub fn ipc_endpoint_path() -> PathBuf {
    let base = std::env::var_os("TEMP")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("flashshot-ipc.port")
}

/// Active IPC listener whose socket/port file and worker thread are cleaned up on drop.
pub struct IpcServer {
    endpoint: PathBuf,
    stop: Arc<AtomicBool>,
    #[cfg(windows)]
    port: u16,
    thread: Option<JoinHandle<()>>,
}

impl Drop for IpcServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wake the blocking accept call so the thread exits promptly.
        #[cfg(unix)]
        {
            let _ = std::os::unix::net::UnixStream::connect(&self.endpoint);
        }
        #[cfg(windows)]
        {
            let _ = std::net::TcpStream::connect(("127.0.0.1", self.port));
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        let _ = std::fs::remove_file(&self.endpoint);
    }
}

fn handle_stream<S: std::io::Read + std::io::Write>(
    mut stream: S,
    on_cmd: &(impl Fn(IpcCommand) -> IpcResponse + Send + Sync),
) {
    let mut reader = BufReader::new(&mut stream);
    let mut line = String::new();
    if reader.read_line(&mut line).ok().unwrap_or(0) == 0 {
        return;
    }
    drop(reader);

    let resp = match decode_command(&line) {
        Ok(cmd) => on_cmd(cmd),
        Err(err) => IpcResponse::Err(err),
    };
    let encoded = encode_response(&resp);
    let _ = stream.write_all(encoded.as_bytes());
    let _ = stream.flush();
}

#[cfg(unix)]
fn send_to_path(path: &Path, cmd: IpcCommand) -> Result<IpcResponse, String> {
    let mut stream = std::os::unix::net::UnixStream::connect(path).map_err(|e| e.to_string())?;
    let _ = stream.set_read_timeout(Some(IPC_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IPC_TIMEOUT));
    stream
        .write_all(encode_command(cmd).as_bytes())
        .map_err(|e| e.to_string())?;
    stream.flush().map_err(|e| e.to_string())?;

    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).map_err(|e| e.to_string())?;
    decode_response(&line)
}

#[cfg(windows)]
fn send_to_path(path: &Path, cmd: IpcCommand) -> Result<IpcResponse, String> {
    let raw_port = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let port: u16 = raw_port
        .trim()
        .parse()
        .map_err(|e: std::num::ParseIntError| e.to_string())?;
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream =
        std::net::TcpStream::connect_timeout(&addr, IPC_TIMEOUT).map_err(|e| e.to_string())?;
    let _ = stream.set_read_timeout(Some(IPC_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IPC_TIMEOUT));
    stream
        .write_all(encode_command(cmd).as_bytes())
        .map_err(|e| e.to_string())?;
    stream.flush().map_err(|e| e.to_string())?;

    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).map_err(|e| e.to_string())?;
    decode_response(&line)
}

/// Sends an IPC command to the currently running instance.
pub fn send_ipc_command(cmd: IpcCommand) -> Result<IpcResponse, String> {
    send_to_path(&ipc_endpoint_path(), cmd)
}

/// Attempts to wake a running instance; returns `true` when it replied successfully.
pub fn try_wake_running_instance(cmd: IpcCommand) -> bool {
    matches!(
        send_ipc_command(cmd),
        Ok(IpcResponse::Ok | IpcResponse::Pong)
    )
}

#[cfg(unix)]
fn start_server_at(
    path: PathBuf,
    on_cmd: impl Fn(IpcCommand) -> IpcResponse + Send + Sync + 'static,
) -> Result<IpcServer, String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    if path.exists() {
        let _ = std::fs::remove_file(&path);
    }

    let listener = std::os::unix::net::UnixListener::bind(&path).map_err(|e| e.to_string())?;
    let stop = Arc::new(AtomicBool::new(false));
    let stop_flag = Arc::clone(&stop);

    let thread = std::thread::spawn(move || {
        for incoming in listener.incoming() {
            if stop_flag.load(Ordering::SeqCst) {
                break;
            }
            if let Ok(stream) = incoming {
                let _ = stream.set_read_timeout(Some(IPC_TIMEOUT));
                let _ = stream.set_write_timeout(Some(IPC_TIMEOUT));
                handle_stream(stream, &on_cmd);
            }
        }
    });

    Ok(IpcServer {
        endpoint: path,
        stop,
        thread: Some(thread),
    })
}

#[cfg(windows)]
fn start_server_at(
    path: PathBuf,
    on_cmd: impl Fn(IpcCommand) -> IpcResponse + Send + Sync + 'static,
) -> Result<IpcServer, String> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    std::fs::write(&path, format!("{port}\n")).map_err(|e| e.to_string())?;

    let stop = Arc::new(AtomicBool::new(false));
    let stop_flag = Arc::clone(&stop);

    let thread = std::thread::spawn(move || {
        for incoming in listener.incoming() {
            if stop_flag.load(Ordering::SeqCst) {
                break;
            }
            if let Ok(stream) = incoming {
                let _ = stream.set_read_timeout(Some(IPC_TIMEOUT));
                let _ = stream.set_write_timeout(Some(IPC_TIMEOUT));
                handle_stream(stream, &on_cmd);
            }
        }
    });

    Ok(IpcServer {
        endpoint: path,
        stop,
        port,
        thread: Some(thread),
    })
}

/// Starts the IPC listener at the default platform endpoint path.
pub fn start_ipc_server(
    on_cmd: impl Fn(IpcCommand) -> IpcResponse + Send + Sync + 'static,
) -> Result<IpcServer, String> {
    start_server_at(ipc_endpoint_path(), on_cmd)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_and_decodes_commands_and_responses() {
        for (cmd, wire) in [
            (IpcCommand::Capture, "CAPTURE\n"),
            (IpcCommand::Full, "FULL\n"),
            (IpcCommand::Quit, "QUIT\n"),
            (IpcCommand::Ping, "PING\n"),
        ] {
            assert_eq!(encode_command(cmd), wire);
            assert_eq!(decode_command(wire), Ok(cmd));
        }
        assert!(decode_command("NOPE\n").is_err());

        assert_eq!(encode_response(&IpcResponse::Ok), "OK\n");
        assert_eq!(decode_response("OK\n"), Ok(IpcResponse::Ok));
        assert_eq!(encode_response(&IpcResponse::Pong), "PONG\n");
        assert_eq!(decode_response("PONG\n"), Ok(IpcResponse::Pong));
        assert_eq!(
            encode_response(&IpcResponse::Err("line1\nline2".into())),
            "ERR:line1 line2\n"
        );
        assert_eq!(
            decode_response("ERR:boom\n"),
            Ok(IpcResponse::Err("boom".into()))
        );
        assert!(decode_response("UNKNOWN").is_err());
    }

    #[test]
    fn roundtrips_ipc_commands_in_process() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "flashshot-ipc-test-{}-{nanos}.sock",
            std::process::id()
        ));

        let server = start_server_at(path.clone(), |cmd| match cmd {
            IpcCommand::Ping => IpcResponse::Pong,
            IpcCommand::Capture | IpcCommand::Full | IpcCommand::Quit => IpcResponse::Ok,
        })
        .expect("start server");

        assert_eq!(send_to_path(&path, IpcCommand::Ping), Ok(IpcResponse::Pong));
        assert_eq!(
            send_to_path(&path, IpcCommand::Capture),
            Ok(IpcResponse::Ok)
        );
        assert_eq!(send_to_path(&path, IpcCommand::Full), Ok(IpcResponse::Ok));

        drop(server);
        assert!(!path.exists());
    }
}
