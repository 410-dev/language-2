//! `language-2 dap`: the Debug Adapter Protocol over stdin / stdout. Starts the program in a
//! process of its own, passes requests and answers on, and turns what the program prints into
//! `output` events. Besides the protocol's own requests there are:
//!
//! - `l2/input {text}`: writes to the program's standard input; `l2/closeInput` ends it
//! - `l2/bytecode {frameId}`: instructions, handlers and operand stack of a frame
//! - `l2/setInstructionBreakpoints {breakpoints: [{chunk, pc}]}`

use super::LINK_VAR;
use serde_json::{json, Value};
use std::hash::{BuildHasher, Hasher};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Sender};
use std::time::{Duration, Instant};

enum Msg {
    /// From the editor; `None` = its stream ended.
    Editor(Option<Value>),
    /// From the program's debugger thread.
    Program(Value),
    Output(&'static str, String),
    /// One of the program's three streams ended.
    Ended,
}

struct Running {
    child: Child,
    input: Option<ChildStdin>,
    link: TcpStream,
    /// Streams that are still open.
    open: u32,
}

struct Adapter {
    seq: i64,
    running: Option<Running>,
    /// `launch` arguments that `configurationDone` needs.
    stop_on_entry: bool,
    tx: Sender<Msg>,
}

fn read_message(r: &mut impl BufRead) -> Option<Value> {
    let mut len = None;
    loop {
        let mut line = String::new();
        if r.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some(v) = line.strip_prefix("Content-Length:") {
            len = v.trim().parse::<usize>().ok();
        }
    }
    let mut buf = vec![0u8; len?];
    r.read_exact(&mut buf).ok()?;
    serde_json::from_slice(&buf).ok()
}

/// Passes a stream of the program on, never splitting a character.
fn pump(mut r: impl Read + Send + 'static, category: &'static str, tx: Sender<Msg>) {
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        let mut rest: Vec<u8> = Vec::new();
        loop {
            let n = match r.read(&mut buf) {
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                r => r.unwrap_or(0),
            };
            rest.extend_from_slice(&buf[..n]);
            let whole = match std::str::from_utf8(&rest) {
                Err(e) if n > 0 && e.error_len().is_none() => e.valid_up_to(),
                _ => rest.len(),
            };
            if whole > 0 {
                let text = String::from_utf8_lossy(&rest[..whole]).into_owned();
                rest.drain(..whole);
                let _ = tx.send(Msg::Output(category, text));
            }
            if n == 0 {
                let _ = tx.send(Msg::Ended);
                return;
            }
        }
    });
}

/// A password that other local programs cannot guess.
fn password() -> String {
    let word = || {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
        h.finish()
    };
    format!("{:016x}{:016x}", word(), word())
}

impl Adapter {
    fn send(&mut self, mut v: Value) {
        self.seq += 1;
        v["seq"] = json!(self.seq);
        let body = v.to_string();
        let mut o = std::io::stdout().lock();
        let _ = write!(o, "Content-Length: {}\r\n\r\n{}", body.len(), body).and_then(|_| o.flush());
    }

    fn event(&mut self, name: &str, body: Value) {
        self.send(json!({"type": "event", "event": name, "body": body}));
    }

    fn reply(&mut self, req: &Value, body: Value) {
        self.send(json!({"type": "response", "request_seq": req["seq"], "command": req["command"], "success": true, "body": body}));
    }

    fn fail(&mut self, req: &Value, msg: &str) {
        self.send(json!({"type": "response", "request_seq": req["seq"], "command": req["command"], "success": false, "message": msg, "body": {"error": {"id": 1, "format": msg}}}));
    }

    // ------------------------------------------------------------------ the program
    /// Starts the program and waits until it is compiled and connected.
    fn launch(&mut self, args: &Value) -> Result<(), String> {
        let program = args["program"].as_str().ok_or("launch: 'program'이 없습니다")?;
        let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|e| e.to_string())?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let secret = password();
        let mut cmd = Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
        cmd.arg("debuggee").arg(program);
        cmd.args(args["args"].as_array().into_iter().flatten().filter_map(|a| a.as_str()));
        if let Some(d) = args["cwd"].as_str() {
            cmd.current_dir(d);
        }
        for (k, v) in args["env"].as_object().into_iter().flatten() {
            if let Some(v) = v.as_str() {
                cmd.env(k, v);
            }
        }
        cmd.env(LINK_VAR, format!("{}:{}", port, secret));
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| format!("{}: {}", program, e))?;
        let deadline = Instant::now() + Duration::from_secs(120);
        let link = loop {
            if let Ok((s, _)) = listener.accept() {
                let _ = s.set_nonblocking(false);
                let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
                let mut r = BufReader::new(s.try_clone().map_err(|e| e.to_string())?);
                let mut line = String::new();
                if r.read_line(&mut line).is_ok() && line.trim_end() == secret {
                    let _ = s.set_read_timeout(None);
                    let _ = s.set_nodelay(true);
                    break (s, r);
                }
                continue;
            }
            if let Ok(Some(_)) = child.try_wait() {
                let _ = child.stdin.take();
                let mut text = String::new();
                if let Some(mut e) = child.stderr.take() {
                    let _ = e.read_to_string(&mut text);
                }
                self.event("output", json!({"category": "stderr", "output": text}));
                return Err("컴파일하지 못했습니다".into());
            }
            if Instant::now() > deadline {
                let _ = child.kill();
                return Err("프로그램이 시작되지 않습니다".into());
            }
            std::thread::sleep(Duration::from_millis(3));
        };
        let (stream, reader) = link;
        pump(child.stdout.take().unwrap(), "stdout", self.tx.clone());
        pump(child.stderr.take().unwrap(), "stderr", self.tx.clone());
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            for line in reader.lines() {
                let Ok(line) = line else { break };
                if let Ok(v) = serde_json::from_str(&line) {
                    let _ = tx.send(Msg::Program(v));
                }
            }
            let _ = tx.send(Msg::Ended);
        });
        self.running = Some(Running { input: child.stdin.take(), child, link: stream, open: 3 });
        Ok(())
    }

    fn stop(&mut self) {
        if let Some(r) = self.running.as_mut() {
            let _ = r.child.kill();
        }
    }

    fn pass_on(&mut self, req: &Value) {
        let sent = match self.running.as_mut() {
            Some(r) => writeln!(r.link, "{}", req).and_then(|_| r.link.flush()).is_ok(),
            None => false,
        };
        if !sent {
            self.fail(req, "실행 중인 프로그램이 없습니다");
        }
    }

    // ------------------------------------------------------------------ requests
    /// Returns false when the adapter is to end.
    fn request(&mut self, mut req: Value) -> bool {
        let command = req["command"].as_str().unwrap_or("").to_string();
        match command.as_str() {
            "initialize" => self.reply(
                &req,
                json!({
                    "supportsConfigurationDoneRequest": true,
                    "supportsConditionalBreakpoints": true,
                    "supportsLogPoints": true,
                    "supportsEvaluateForHovers": true,
                    "supportsSteppingGranularity": true,
                    "supportsTerminateRequest": true,
                    "supportsExceptionInfoRequest": true,
                    "supportsDelayedStackTraceLoading": true,
                    "exceptionBreakpointFilters": [
                        {"filter": "uncaught", "label": "잡히지 않은 예외", "default": true},
                        {"filter": "all", "label": "모든 예외", "default": false},
                    ],
                }),
            ),
            "launch" => {
                if self.running.is_some() {
                    self.fail(&req, "프로그램이 이미 실행 중입니다");
                    return true;
                }
                self.stop_on_entry = req["arguments"]["stopOnEntry"].as_bool().unwrap_or(false);
                let args = req["arguments"].clone();
                match self.launch(&args) {
                    Ok(()) => {
                        self.reply(&req, json!({}));
                        self.event("initialized", json!({}));
                    }
                    Err(e) => {
                        self.fail(&req, &e);
                        self.event("terminated", json!({}));
                    }
                }
            }
            "configurationDone" => {
                req["arguments"] = json!({"stopOnEntry": self.stop_on_entry});
                self.pass_on(&req);
            }
            "l2/input" | "l2/closeInput" => {
                if let Some(r) = self.running.as_mut() {
                    if command == "l2/closeInput" {
                        r.input = None;
                    } else if let Some(i) = r.input.as_mut() {
                        let _ = i.write_all(req["arguments"]["text"].as_str().unwrap_or("").as_bytes()).and_then(|_| i.flush());
                    }
                }
                self.reply(&req, json!({}));
            }
            "terminate" => {
                self.stop();
                self.reply(&req, json!({}));
            }
            "disconnect" => {
                self.stop();
                self.reply(&req, json!({}));
                return false;
            }
            _ => self.pass_on(&req),
        }
        true
    }

    /// A stream of the program ended; after the last one the program is over.
    fn ended(&mut self) {
        let Some(r) = self.running.as_mut() else { return };
        r.open -= 1;
        if r.open > 0 {
            return;
        }
        let code = r.child.wait().ok().and_then(|s| s.code()).unwrap_or(-1);
        self.running = None;
        self.event("exited", json!({"exitCode": code}));
        self.event("terminated", json!({}));
    }
}

/// Runs the adapter until the editor disconnects. Returns the exit code.
pub fn serve() -> i32 {
    let (tx, rx) = channel();
    let mut a = Adapter { seq: 0, running: None, stop_on_entry: false, tx: tx.clone() };
    std::thread::spawn(move || {
        let mut r = BufReader::new(std::io::stdin());
        while let Some(m) = read_message(&mut r) {
            if tx.send(Msg::Editor(Some(m))).is_err() {
                return;
            }
        }
        let _ = tx.send(Msg::Editor(None));
    });
    for m in rx {
        match m {
            Msg::Editor(Some(req)) => {
                if !a.request(req) {
                    break;
                }
            }
            Msg::Editor(None) => break,
            Msg::Program(v) => {
                if v["type"] != "ready" {
                    a.send(v);
                }
            }
            Msg::Output(category, text) => a.event("output", json!({"category": category, "output": text})),
            Msg::Ended => a.ended(),
        }
    }
    // the program does not outlive its debugger
    a.stop();
    if let Some(mut r) = a.running.take() {
        let _ = r.child.wait();
    }
    0
}
