//! The link between `halos-mcp` and the open app.
//!
//! The app listens on a local port (127.0.0.1 only) and writes the port and a random
//! token to [`discovery_path`]. `halos-mcp` reads that file and sends one JSON line per
//! tool call: `{"token","tool","args"}`; the app answers `{"ok": ...}` or
//! `{"error": "..."}`. Without the token a connection is ignored.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Serialize, Deserialize)]
pub struct Discovery {
    pub port: u16,
    pub token: String,
    pub pid: u32,
}

/// Where the open app says how to reach it (the user's temp folder).
pub fn discovery_path() -> PathBuf {
    std::env::temp_dir().join("halos-agent.json")
}

/// A tool call that came in from an agent, for the app to run on its UI thread.
pub struct Request {
    pub tool: String,
    pub args: Value,
    pub reply: Sender<Result<Value, String>>,
}

/// Removes the discovery file when the app closes.
pub struct Listening {
    token: String,
}

impl Drop for Listening {
    fn drop(&mut self) {
        // Only if it's still ours (another Halos may have started since).
        let path = discovery_path();
        if let Ok(text) = std::fs::read_to_string(&path)
            && serde_json::from_str::<Discovery>(&text).is_ok_and(|d| d.token == self.token)
        {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Starts listening for agents. Each request is passed to `deliver` (which forwards it
/// to the UI thread and wakes it). Nothing runs while no agent is connected.
pub fn listen(deliver: impl Fn(Request) + Send + Sync + 'static) -> std::io::Result<Listening> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let port = listener.local_addr()?.port();
    let token = uuid::Uuid::new_v4().simple().to_string();
    let disc = Discovery { port, token: token.clone(), pid: std::process::id() };
    std::fs::write(discovery_path(), serde_json::to_string(&disc).unwrap_or_default())?;
    let deliver = std::sync::Arc::new(deliver);
    let tok = token.clone();
    std::thread::Builder::new().name("halos-agent-listen".into()).spawn(move || {
        for stream in listener.incoming().flatten() {
            let (deliver, tok) = (deliver.clone(), tok.clone());
            let _ = std::thread::Builder::new().name("halos-agent-conn".into()).spawn(move || serve(stream, &tok, &*deliver));
        }
    })?;
    Ok(Listening { token })
}

fn serve(stream: TcpStream, token: &str, deliver: &dyn Fn(Request)) {
    let Ok(mut out) = stream.try_clone() else { return };
    for line in BufReader::new(stream).lines() {
        let Ok(line) = line else { return };
        let answer = match serde_json::from_str::<Value>(&line) {
            Ok(v) if v.get("token").and_then(Value::as_str) == Some(token) => {
                let (tx, rx) = channel();
                let tool = v.get("tool").and_then(Value::as_str).unwrap_or_default().to_string();
                let long = tool == "export_video" || tool == crate::encore_tools::NAME || tool == crate::light_tools::NAME || tool == crate::roto_tools::NAME || crate::sound_tools::is(&tool);
                deliver(Request { tool, args: v.get("args").cloned().unwrap_or(json!({})), reply: tx });
                // Work that takes its time answers when it is done, however long that is.
                match rx.recv_timeout(Duration::from_secs(if long { 6 * 3600 } else { 120 })) {
                    Ok(Ok(v)) => json!({ "ok": v }),
                    Ok(Err(e)) => json!({ "error": e }),
                    Err(_) => json!({ "error": "Halos didn't answer (busy or closed)" }),
                }
            }
            // Wrong or missing token: not one of ours.
            Ok(_) => return,
            Err(e) => json!({ "error": format!("bad request: {e}") }),
        };
        if writeln!(out, "{answer}").is_err() {
            return;
        }
    }
}

/// A connection to the open app, if there is one.
pub struct Client {
    stream: BufReader<TcpStream>,
    token: String,
}

impl Client {
    pub fn connect() -> Option<Client> {
        let d: Discovery = serde_json::from_str(&std::fs::read_to_string(discovery_path()).ok()?).ok()?;
        let stream = TcpStream::connect_timeout(&([127, 0, 0, 1], d.port).into(), Duration::from_millis(300)).ok()?;
        Some(Client { stream: BufReader::new(stream), token: d.token })
    }

    pub fn call(&mut self, tool: &str, args: &Value) -> Result<Result<Value, String>, std::io::Error> {
        let line = json!({ "token": self.token, "tool": tool, "args": args }).to_string();
        writeln!(self.stream.get_mut(), "{line}")?;
        let mut answer = String::new();
        if self.stream.read_line(&mut answer)? == 0 {
            return Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "Halos closed the connection"));
        }
        let v: Value = serde_json::from_str(&answer).map_err(std::io::Error::other)?;
        Ok(match v.get("ok") {
            Some(ok) => Ok(ok.clone()),
            None => Err(v.get("error").and_then(Value::as_str).unwrap_or("unknown error").to_string()),
        })
    }
}
