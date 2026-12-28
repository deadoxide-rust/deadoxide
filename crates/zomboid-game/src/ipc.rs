//! Live Unix-socket NDJSON IPC between a running `zomboid-client` and `zomboid-ctl`
//! (modeled after `horizon-ctl` in `rdbtCVS/horizon`).
use crate::commands::GameCommand;
use crate::snapshot::GameSnapshot;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum IpcRequest {
    State,
    Command { command: GameCommand },
    Shot { path: String },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum IpcResponse {
    Ok {
        #[serde(skip_serializing_if = "Option::is_none")]
        state: Option<Box<GameSnapshot>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
    Error {
        message: String,
    },
}

#[cfg(unix)]
pub mod unix {
    use super::*;
    use anyhow::{Context, Result};
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::Path;

    /// Non-blocking Unix domain socket server hosted by `zomboid-client --ipc <path>`.
    pub struct IpcServer {
        listener: UnixListener,
        path: std::path::PathBuf,
    }

    impl IpcServer {
        pub fn bind(path: &Path) -> Result<Self> {
            if path.exists() {
                let _ = std::fs::remove_file(path);
            }
            let listener = UnixListener::bind(path)
                .with_context(|| format!("bind IPC socket {}", path.display()))?;
            listener.set_nonblocking(true)?;
            Ok(Self {
                listener,
                path: path.to_path_buf(),
            })
        }

        /// Poll all pending connections and handle one NDJSON request per connection.
        pub fn poll<F>(&self, mut handle: F)
        where
            F: FnMut(IpcRequest) -> IpcResponse,
        {
            while let Ok((mut stream, _)) = self.listener.accept() {
                let _ = stream.set_nonblocking(false);
                let mut reader = BufReader::new(&stream);
                let mut line = String::new();
                let resp = match reader.read_line(&mut line) {
                    Ok(0) => continue,
                    Ok(_) => match serde_json::from_str::<IpcRequest>(line.trim()) {
                        Ok(req) => handle(req),
                        Err(e) => IpcResponse::Error {
                            message: format!("invalid JSON request: {e}"),
                        },
                    },
                    Err(e) => IpcResponse::Error {
                        message: format!("read error: {e}"),
                    },
                };
                if let Ok(json) = serde_json::to_string(&resp) {
                    let _ = writeln!(stream, "{json}");
                    let _ = stream.flush();
                }
            }
        }
    }

    impl Drop for IpcServer {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.path);
        }
    }

    /// Send a single `IpcRequest` to a running `zomboid-client` and return its `IpcResponse`.
    pub fn send_request(path: &Path, req: &IpcRequest) -> Result<IpcResponse> {
        let mut stream = UnixStream::connect(path)
            .with_context(|| format!("connect IPC socket {}", path.display()))?;
        let line = serde_json::to_string(req)?;
        writeln!(stream, "{line}")?;
        stream.flush()?;
        let mut reader = BufReader::new(stream);
        let mut resp_line = String::new();
        reader.read_line(&mut resp_line)?;
        let resp: IpcResponse = serde_json::from_str(resp_line.trim())
            .with_context(|| format!("parse IPC response: {resp_line}"))?;
        Ok(resp)
    }
}
