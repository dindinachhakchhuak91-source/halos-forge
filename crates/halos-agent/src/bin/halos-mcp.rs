//! `halos-mcp`: Halos as a Model Context Protocol server (stdio, JSON-RPC 2.0).
//!
//! Add it to any MCP client (Claude Desktop/Code, OpenAI Agents/Codex, Gemini CLI...)
//! and the model can edit video with Halos's tools. When the Halos app is open the
//! tools act on it live; otherwise on a project in the background.

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use halos_agent::bridge::Client;
use halos_agent::{Host, Session, tools};
use serde_json::{Value, json};

const PROTOCOL: &str = "2025-06-18";

struct Server {
    session: Session,
    live: Option<Client>,
}

impl Server {
    /// The open app, if it's running (reconnects when it was restarted).
    fn live(&mut self) -> Option<&mut Client> {
        if self.live.is_none() {
            self.live = Client::connect();
        }
        self.live.as_mut()
    }

    fn call_tool(&mut self, name: &str, args: &Value) -> Result<Value, String> {
        if name == "launch_app" {
            return self.launch_app(args);
        }
        if self.live().is_some() {
            let client = self.live.as_mut().expect("connected");
            match client.call(name, args) {
                Ok(r) => return r,
                // The app went away: forget it and work headless.
                Err(_) => self.live = None,
            }
        }
        tools::call(&mut self.session, name, args)
    }

    fn launch_app(&mut self, args: &Value) -> Result<Value, String> {
        let path = args.get("path").and_then(Value::as_str).map(PathBuf::from);
        if let Some(c) = self.live() {
            let r = match &path {
                Some(p) => c.call("open_project", &json!({ "path": p })),
                None => c.call("get_project", &json!({})).map(|r| r.map(|v| json!({ "already_open": true, "project": v }))),
            };
            match r {
                Ok(r) => return r,
                // The app it was connected to has closed: start a new one below.
                Err(_) => self.live = None,
            }
        }
        let path = match path {
            Some(p) => Some(p),
            None if self.session.dirty() => {
                if self.session.project_path().is_none() {
                    return Err("the project has unsaved changes and no file: call save_project with a path first".into());
                }
                self.session.save(None)?;
                self.session.project_path()
            }
            None => self.session.project_path(),
        };
        let exe = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name(if cfg!(windows) { "halos.exe" } else { "halos" });
        if !exe.is_file() {
            return Err(format!("Halos app not found at {}", exe.display()));
        }
        let mut cmd = std::process::Command::new(&exe);
        if let Some(p) = &path {
            cmd.arg(p);
        }
        // The app must not hold on to the pipes to the AI client.
        let none = std::process::Stdio::null;
        cmd.stdin(none()).stdout(none()).stderr(none());
        cmd.spawn().map_err(|e| format!("couldn't start Halos: {e}"))?;
        // Wait for it to start listening (a fresh discovery file from the new process).
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(30) {
            std::thread::sleep(Duration::from_millis(300));
            if let Some(c) = Client::connect()
                && let Ok(Ok(v)) = { let mut c = c; let r = c.call("get_project", &json!({})); self.live = Some(c); r }
            {
                return Ok(json!({ "launched": true, "project": v }));
            }
            self.live = None;
        }
        Err("Halos started but didn't answer within 30 s".into())
    }
}

fn tool_result(name: &str, r: Result<Value, String>) -> Value {
    match r {
        Ok(mut v) => {
            // Pictures come back as images the model can look at.
            if matches!(name, "snapshot" | "sound_look")
                && let Some(png) = v.get("png").and_then(Value::as_str).map(str::to_string)
            {
                if let Some(o) = v.as_object_mut() {
                    o.remove("png");
                }
                return json!({ "content": [{ "type": "image", "data": png, "mimeType": "image/png" }, { "type": "text", "text": v.to_string() }] });
            }
            json!({ "content": [{ "type": "text", "text": serde_json::to_string_pretty(&v).unwrap_or_default() }], "structuredContent": if v.is_object() { v } else { json!({ "result": v }) } })
        }
        Err(e) => json!({ "content": [{ "type": "text", "text": e }], "isError": true }),
    }
}

fn handle(server: &mut Server, msg: &Value) -> Option<Value> {
    let id = msg.get("id").cloned();
    let method = msg.get("method").and_then(Value::as_str).unwrap_or_default();
    let params = msg.get("params").cloned().unwrap_or(json!({}));
    let result = match method {
        "initialize" => Ok(json!({
            "protocolVersion": params.get("protocolVersion").and_then(Value::as_str).unwrap_or(PROTOCOL),
            "capabilities": { "tools": { "listChanged": false } },
            "serverInfo": { "name": "halos", "title": "Halos video editor", "version": env!("CARGO_PKG_VERSION") },
            "instructions": tools::INSTRUCTIONS,
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools::list().into_iter().map(|t| json!({ "name": t.name, "description": t.description, "inputSchema": t.schema })).collect::<Vec<_>>() })),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or_default().to_string();
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            Ok(tool_result(&name, server.call_tool(&name, &args)))
        }
        // Notifications (no id) need no answer.
        _ if id.is_none() => return None,
        "resources/list" => Ok(json!({ "resources": [] })),
        "prompts/list" => Ok(json!({ "prompts": [] })),
        m => Err(json!({ "code": -32601, "message": format!("method not found: {m}") })),
    };
    let id = id?;
    Some(match result {
        Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
        Err(e) => json!({ "jsonrpc": "2.0", "id": id, "error": e }),
    })
}

fn main() {
    // Started by itself to look at one plug-in, in case it crashes.
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|a| a == halos_audio::plugins::CHECK) {
        if let Some(f) = args.next() {
            halos_audio::plugins::answer(std::path::Path::new(&f));
        }
        return;
    }
    // Or to make one normal map for Advance Lighting, which a graphics driver may not survive.
    let mut args = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned());
    let what = args.next();
    if what.as_deref() == Some(halos_roto::FOLLOW) {
        halos_roto::answer(&args.next().unwrap_or_default());
        return;
    }
    // Or to give recordings another voice, for the Advance Voice Changer.
    if what.as_deref() == Some(halos_voice::CHANGE) {
        halos_voice::answer(&args.next().unwrap_or_default());
        return;
    }
    if what.is_some_and(|a| a == halos_normals::MAKE) {
        if let Some(job) = args.next() {
            halos_normals::answer(&job);
        }
        return;
    }
    let mut server = Server { session: Session::default(), live: None };
    // A project to work on headless can be given: halos-mcp path/to/Project.hls
    if let Some(p) = std::env::args().nth(1)
        && let Err(e) = server.session.open(p.clone().into())
    {
        eprintln!("halos-mcp: couldn't open {p}: {e}");
    }
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let answer = match serde_json::from_str::<Value>(&line) {
            Ok(Value::Array(batch)) => {
                let r: Vec<Value> = batch.iter().filter_map(|m| handle(&mut server, m)).collect();
                (!r.is_empty()).then(|| json!(r))
            }
            Ok(msg) => handle(&mut server, &msg),
            Err(e) => Some(json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": format!("parse error: {e}") } })),
        };
        if let Some(a) = answer
            && (writeln!(out, "{a}").is_err() || out.flush().is_err())
        {
            break;
        }
    }
}
