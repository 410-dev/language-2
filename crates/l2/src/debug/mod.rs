//! The debugger of the bytecode VM (spec 15.5): breakpoints, steps by line or by instruction,
//! frames with their locals and operand stack, watched expressions, stops at exceptions.
//!
//! It speaks the Debug Adapter Protocol (DAP). Two processes take part, so that the program keeps
//! its own standard streams: `language-2 dap` ([`adapter`]) talks to the editor and starts
//! `language-2 debuggee <file>`, which runs the program and answers over a local socket.
//!
//! In the debuggee, a thread of its own reads the requests. Values belong to the thread that made
//! them, so everything about a stopped thread is answered by that thread, which waits for
//! requests in [`Vm::debug_stopped`] until one lets it go on. Threads stop independently.

pub mod adapter;
mod eval;
mod inspect;

use crate::bytecode::{Begin, Chunk, Module};
use crate::diag::SourceMap;
use crate::hir::Program;
use crate::interp::Exc;
use crate::vm::Vm;
use l2_runtime::{builtins, Value};
use serde_json::{json, Value as Json};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};

/// Frame ids and variable references hold the number of their thread times this.
const PER_THREAD: i64 = 1_000_000;
/// Set for the debuggee: the port and the password of its adapter.
const LINK_VAR: &str = "L2_DEBUG_LINK";

// ---------------------------------------------------------------------- shared by all threads
/// A place where the program can stop: the beginning of a statement.
struct Stop {
    file: u32,
    line: u32,
    chunk: u32,
    pc: u32,
}

#[derive(Clone, Debug)]
struct Breakpoint {
    id: i64,
    /// Stop only when this is true.
    condition: Option<String>,
    /// Print this and go on; `{x}` is replaced by the value of `x`.
    log: Option<String>,
}

/// Breakpoints by chunk and instruction.
type Table = HashMap<u32, HashMap<u32, Breakpoint>>;

struct ThreadLink {
    name: String,
    tx: Sender<Json>,
    stopped: Arc<AtomicBool>,
    pause: Arc<AtomicBool>,
}

pub struct Shared {
    out: Mutex<TcpStream>,
    stops: Vec<Stop>,
    /// Path on disk of every source file (the standard library is written out for it).
    paths: Vec<PathBuf>,
    /// Files of the standard library: steps pass through them.
    library: Vec<bool>,
    /// By file: breakpoints on lines. By (chunk, instruction): the others.
    by_file: Mutex<HashMap<u32, Table>>,
    by_instruction: Mutex<Table>,
    /// Counts the changes of the breakpoints.
    version: AtomicU64,
    next_id: AtomicU64,
    threads: Mutex<HashMap<i64, ThreadLink>>,
    /// 0 = never stop at exceptions, 1 = at those nobody catches, 2 = at all.
    exceptions: AtomicU8,
    start: (Mutex<Option<bool>>, Condvar),
}

impl Shared {
    fn send(&self, v: Json) {
        let mut o = self.out.lock().unwrap();
        let _ = writeln!(o, "{}", v).and_then(|_| o.flush());
    }

    fn event(&self, name: &str, body: Json) {
        self.send(json!({"type": "event", "event": name, "body": body}));
    }

    fn reply(&self, req: &Json, body: Json) {
        self.send(json!({"type": "response", "request_seq": req["seq"], "command": req["command"], "success": true, "body": body}));
    }

    fn fail(&self, req: &Json, msg: &str) {
        self.send(json!({"type": "response", "request_seq": req["seq"], "command": req["command"], "success": false, "message": msg, "body": {"error": {"id": 1, "format": msg}}}));
    }

    fn new_id(&self) -> i64 {
        self.next_id.fetch_add(1, Ordering::SeqCst) as i64 + 1
    }

    // ------------------------------------------------------------------ requests
    fn set_breakpoints(&self, req: &Json) {
        let args = &req["arguments"];
        let path = args["source"]["path"].as_str().unwrap_or("");
        let same = |p: &PathBuf| {
            let q = std::path::Path::new(path);
            p == q || matches!((p.canonicalize(), q.canonicalize()), (Ok(a), Ok(b)) if a == b)
        };
        let file = self.paths.iter().position(same).map(|i| i as u32);
        let mut table: Table = HashMap::new();
        let mut out = Vec::new();
        for b in args["breakpoints"].as_array().into_iter().flatten() {
            let id = self.new_id();
            let line = b["line"].as_u64().unwrap_or(0) as u32;
            let text = |k: &str| b[k].as_str().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
            // the next line with code
            let at = file.and_then(|f| self.stops.iter().filter(|s| s.file == f && s.line >= line).map(|s| s.line).min());
            let Some(at) = at else {
                let why = if file.is_some() { "이 줄 아래에는 실행되는 코드가 없습니다" } else { "프로그램이 이 파일을 쓰지 않습니다" };
                out.push(json!({"id": id, "verified": false, "line": line, "message": why}));
                continue;
            };
            let bp = Breakpoint { id, condition: text("condition"), log: text("logMessage") };
            for s in self.stops.iter().filter(|s| Some(s.file) == file && s.line == at) {
                table.entry(s.chunk).or_default().insert(s.pc, bp.clone());
            }
            out.push(json!({"id": id, "verified": true, "line": at}));
        }
        if let Some(f) = file {
            self.by_file.lock().unwrap().insert(f, table);
            self.version.fetch_add(1, Ordering::SeqCst);
        }
        self.reply(req, json!({"breakpoints": out}));
    }

    fn set_instruction_breakpoints(&self, req: &Json) {
        let mut table: Table = HashMap::new();
        let mut out = Vec::new();
        for b in req["arguments"]["breakpoints"].as_array().into_iter().flatten() {
            let id = self.new_id();
            let (Some(c), Some(pc)) = (b["chunk"].as_u64(), b["pc"].as_u64()) else { continue };
            table.entry(c as u32).or_default().insert(pc as u32, Breakpoint { id, condition: None, log: None });
            out.push(json!({"id": id, "verified": true}));
        }
        *self.by_instruction.lock().unwrap() = table;
        self.version.fetch_add(1, Ordering::SeqCst);
        self.reply(req, json!({"breakpoints": out}));
    }

    fn handle(&self, req: Json) {
        let args = &req["arguments"];
        match req["command"].as_str().unwrap_or("") {
            "setBreakpoints" => self.set_breakpoints(&req),
            "l2/setInstructionBreakpoints" => self.set_instruction_breakpoints(&req),
            "setExceptionBreakpoints" => {
                let on = |n: &str| args["filters"].as_array().into_iter().flatten().any(|f| f == n);
                self.exceptions.store(if on("all") { 2 } else { on("uncaught") as u8 }, Ordering::SeqCst);
                self.reply(&req, json!({}));
            }
            "configurationDone" => {
                self.reply(&req, json!({}));
                *self.start.0.lock().unwrap() = Some(args["stopOnEntry"].as_bool().unwrap_or(false));
                self.start.1.notify_all();
            }
            "threads" => {
                let mut ts: Vec<(i64, String)> = self.threads.lock().unwrap().iter().map(|(i, t)| (*i, t.name.clone())).collect();
                ts.sort();
                self.reply(&req, json!({"threads": ts.into_iter().map(|(i, n)| json!({"id": i, "name": n})).collect::<Vec<_>>()}));
            }
            "pause" => {
                let want = args["threadId"].as_i64().unwrap_or(0);
                for (id, t) in self.threads.lock().unwrap().iter() {
                    if (want == 0 || *id == want) && !t.stopped.load(Ordering::SeqCst) {
                        t.pause.store(true, Ordering::SeqCst);
                    }
                }
                self.reply(&req, json!({}));
            }
            // everything else is about one stopped thread
            _ => {
                let id = args["threadId"]
                    .as_i64()
                    .or_else(|| args["frameId"].as_i64().map(|f| f / PER_THREAD))
                    .or_else(|| args["variablesReference"].as_i64().map(|f| f / PER_THREAD))
                    .unwrap_or(1);
                let threads = self.threads.lock().unwrap();
                match threads.get(&id) {
                    Some(t) if t.stopped.load(Ordering::SeqCst) => {
                        let _ = t.tx.send(req);
                    }
                    Some(_) => self.fail(&req, "스레드가 실행 중입니다"),
                    None => self.fail(&req, "그런 스레드가 없습니다"),
                }
            }
        }
    }
}

// ---------------------------------------------------------------------- one thread
/// What makes a running thread stop again.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    /// Only breakpoints, exceptions and pauses.
    Run,
    /// At the next instruction.
    Instruction,
    /// At the next line, also in a called function.
    In,
    /// At the next line of this function or of a caller.
    Over,
    /// In the caller.
    Out,
}

/// A running function, innermost last. The pointers lead to the storage of `Vm::run`, whose call
/// lies further out on the native stack; they are only read, and only while the thread is
/// stopped below that call.
pub(crate) struct Frame {
    chunk: u32,
    pc: u32,
    locals: *const [Value],
    stack: *const Vec<Value>,
    /// The statement reached last: a line is reported once, not for each of its statements.
    last: (u32, u32),
    last_pc: u32,
}

pub(crate) struct ThreadDebug {
    pub(crate) shared: Arc<Shared>,
    id: i64,
    rx: Receiver<Json>,
    stopped: Arc<AtomicBool>,
    pause: Arc<AtomicBool>,
    frames: Vec<Frame>,
    step: Step,
    /// Where the step began: number of frames, position and instruction.
    from: (usize, (u32, u32), u32),
    /// Stop at the first statement of `main`.
    entry: Option<u32>,
    table: Table,
    version: u64,
    /// Code is run for the debugger itself (`toString()` in a watched expression).
    quiet: u32,
    /// The exception on its way, and whether the stop for it was decided with a catch in sight.
    thrown: Option<(Value, bool)>,
    /// The values behind variable references, until the thread goes on.
    handles: Vec<inspect::Node>,
}

impl ThreadDebug {
    pub(crate) fn new(shared: Arc<Shared>, name: &str) -> Box<ThreadDebug> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::SeqCst) as i64;
        let (tx, rx) = channel();
        let (stopped, pause) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        shared.threads.lock().unwrap().insert(id, ThreadLink { name: name.to_string(), tx, stopped: stopped.clone(), pause: pause.clone() });
        shared.event("thread", json!({"reason": "started", "threadId": id}));
        Box::new(ThreadDebug {
            shared,
            id,
            rx,
            stopped,
            pause,
            frames: Vec::new(),
            step: Step::Run,
            from: (0, (0, 0), 0),
            entry: None,
            table: HashMap::new(),
            version: u64::MAX,
            quiet: 0,
            thrown: None,
            handles: Vec::new(),
        })
    }

    fn load_breakpoints(&mut self) {
        let v = self.shared.version.load(Ordering::SeqCst);
        if v == self.version {
            return;
        }
        self.version = v;
        self.table = self.shared.by_instruction.lock().unwrap().clone();
        for t in self.shared.by_file.lock().unwrap().values() {
            for (chunk, at) in t {
                self.table.entry(*chunk).or_default().extend(at.iter().map(|(pc, b)| (*pc, b.clone())));
            }
        }
    }

    fn is_library(&self, c: &Chunk, pc: u32) -> bool {
        c.spans.get(pc as usize).map(|s| s.line == 0 || self.shared.library.get(s.file as usize).copied().unwrap_or(true)).unwrap_or(true)
    }
}

impl Drop for ThreadDebug {
    fn drop(&mut self) {
        self.shared.threads.lock().unwrap().remove(&self.id);
        self.shared.event("thread", json!({"reason": "exited", "threadId": self.id}));
    }
}

/// Why a thread stops.
struct Reason {
    kind: &'static str,
    text: Option<String>,
    breakpoint: Option<i64>,
}

impl Reason {
    fn of(kind: &'static str) -> Reason {
        Reason { kind, text: None, breakpoint: None }
    }
}

// ---------------------------------------------------------------------- hooks of the VM
impl<'p> Vm<'p> {
    pub(crate) fn debug_enter(&mut self, c: &Chunk) {
        let none: *const [Value] = std::ptr::slice_from_raw_parts(std::ptr::NonNull::<Value>::dangling().as_ptr(), 0);
        if let Some(d) = self.dbg.as_mut() {
            d.frames.push(Frame { chunk: c.id, pc: 0, locals: none, stack: std::ptr::null(), last: (0, 0), last_pc: 0 });
        }
    }

    pub(crate) fn debug_leave(&mut self) {
        if let Some(d) = self.dbg.as_mut() {
            d.frames.pop();
        }
    }

    /// Before the instruction at `pc`.
    #[inline]
    pub(crate) fn debug_op(&mut self, c: &'p Chunk, pc: usize, locals: &[Value], stack: &Vec<Value>) {
        let d = self.dbg.as_mut().unwrap();
        let depth = d.frames.len();
        let f = d.frames.last_mut().unwrap();
        f.pc = pc as u32;
        f.locals = locals;
        f.stack = stack;
        if d.quiet > 0 {
            return;
        }
        let begins = c.stops[pc] != Begin::No;
        let returned = depth < d.from.0;
        // the common case: in the middle of a statement, and nobody waits for it
        if !begins && !returned && d.step != Step::Instruction && !d.pause.load(Ordering::Relaxed) && d.table.is_empty() && d.shared.version.load(Ordering::Relaxed) == d.version {
            return;
        }
        d.load_breakpoints();
        let pc = pc as u32;
        let here = (c.spans[pc as usize].file, c.spans[pc as usize].line);
        let f = d.frames.last_mut().unwrap();
        // the same line again: another statement of it, unless a loop came around
        let again = c.stops[pc as usize] == Begin::Statement;
        let fresh = begins && (f.last != here || (again && pc <= f.last_pc));
        if begins {
            f.last = here;
            f.last_pc = pc;
        }
        let library = d.is_library(c, pc);
        let stepped = match d.step {
            Step::Run => false,
            Step::Instruction => true,
            _ if library && !(d.step == Step::Over && depth == d.from.0) => false,
            Step::Out => returned,
            Step::In => returned || (begins && (depth > d.from.0 || here != d.from.1 || (again && pc <= d.from.2))),
            Step::Over => returned || (begins && depth == d.from.0 && (here != d.from.1 || (again && pc <= d.from.2))),
        };
        let mut reason = None;
        if d.pause.swap(false, Ordering::SeqCst) {
            reason = Some(Reason::of("pause"));
        } else if d.entry == Some(c.id) && begins {
            d.entry = None;
            reason = Some(Reason::of("entry"));
        }
        if reason.is_none() {
            let hit = d.table.get(&c.id).and_then(|t| t.get(&pc)).filter(|_| fresh || !begins || d.step == Step::Instruction).cloned();
            if let Some(b) = hit {
                if self.breakpoint_holds(&b) {
                    reason = Some(Reason { kind: if begins { "breakpoint" } else { "instruction breakpoint" }, text: None, breakpoint: Some(b.id) });
                }
            }
        }
        if reason.is_none() && stepped {
            reason = Some(Reason::of("step"));
        }
        if let Some(r) = reason {
            self.debug_stopped(r);
        }
    }

    /// Whether to stop at a breakpoint that was reached. Prints its message, if it has one.
    fn breakpoint_holds(&mut self, b: &Breakpoint) -> bool {
        let top = self.dbg.as_ref().unwrap().frames.len() - 1;
        if let Some(cond) = &b.condition {
            match self.debug_eval(top, cond) {
                Ok(Value::Bool(false)) => return false,
                Ok(Value::Bool(true)) => {}
                Ok(_) => self.debug_print(&format!("중단점 조건이 Boolean이 아닙니다: {}\n", cond)),
                Err(e) => self.debug_print(&format!("중단점 조건 '{}': {}\n", cond, e)),
            }
        }
        let Some(log) = &b.log else { return true };
        let mut out = String::new();
        let mut rest = log.as_str();
        while let Some(i) = rest.find('{') {
            out.push_str(&rest[..i]);
            let Some(n) = rest[i..].find('}') else { break };
            let expr = &rest[i + 1..i + n];
            match self.debug_eval(top, expr) {
                Ok(Value::Str(s)) => out.push_str(&s),
                Ok(v) => out.push_str(&self.debug_show(&v)),
                Err(e) => out.push_str(&format!("<{}>", e)),
            }
            rest = &rest[i + n + 1..];
        }
        out.push_str(rest);
        self.debug_print(&format!("{}\n", out));
        false
    }

    fn debug_print(&self, text: &str) {
        self.dbg.as_ref().unwrap().shared.event("output", json!({"category": "console", "output": text}));
    }

    /// An instruction of the innermost frame failed; handlers were not looked at yet.
    pub(crate) fn debug_exception(&mut self, e: &Exc, locals: &[Value], stack: &Vec<Value>) {
        let d = self.dbg.as_mut().unwrap();
        let mode = d.shared.exceptions.load(Ordering::Relaxed);
        if mode == 0 || d.quiet > 0 {
            return;
        }
        let Value::Object(o) = &e.0 else { return };
        let f = d.frames.last_mut().unwrap();
        f.locals = locals;
        f.stack = stack;
        let (p, m) = (self.p, self.m);
        let caught = d.frames.iter().any(|f| {
            m.chunks[f.chunk as usize].catches.iter().any(|(ranges, classes)| ranges.iter().any(|(a, b)| (*a..*b).contains(&f.pc)) && classes.iter().any(|k| p.is_subclass(o.class, *k)))
        });
        // the same exception on its way out through other frames and `finally` blocks
        let known = matches!(&d.thrown, Some((Value::Object(x), c)) if Rc::ptr_eq(x, o) && (*c == caught || !*c));
        d.thrown = Some((e.0.clone(), caught));
        if known || (caught && mode < 2) {
            return;
        }
        let text = self.exception_text(&e.0);
        self.debug_stopped(Reason { kind: "exception", text: Some(text), breakpoint: None });
    }

    fn exception_text(&mut self, v: &Value) -> String {
        use l2_runtime::Host;
        let Value::Object(o) = v else { return self.debug_show(v) };
        self.dbg.as_mut().unwrap().quiet += 1;
        let s = self.obj_to_string(o).unwrap_or_else(|_| self.p.classes[o.class as usize].name.clone());
        self.dbg.as_mut().unwrap().quiet -= 1;
        s
    }

    // ------------------------------------------------------------------ stopped
    /// Reports the stop and answers requests until one of them lets the thread go on.
    fn debug_stopped(&mut self, why: Reason) {
        builtins::flush_out();
        let d = self.dbg.as_mut().unwrap();
        d.handles.clear();
        d.step = Step::Run;
        d.from = (0, (0, 0), 0);
        d.stopped.store(true, Ordering::SeqCst);
        let mut body = json!({"reason": why.kind, "threadId": d.id, "allThreadsStopped": false});
        if let Some(t) = &why.text {
            body["text"] = json!(t);
            body["description"] = json!("예외가 발생했습니다");
        }
        if let Some(b) = why.breakpoint {
            body["hitBreakpointIds"] = json!([b]);
        }
        d.shared.event("stopped", body);
        // without an adapter it runs on
        while let Ok(req) = self.dbg.as_ref().unwrap().rx.recv() {
            let args = req["arguments"].clone();
            let instruction = args["granularity"] == "instruction";
            let step = match req["command"].as_str().unwrap_or("") {
                "continue" => Some(Step::Run),
                "next" | "stepIn" if instruction => Some(Step::Instruction),
                "next" => Some(Step::Over),
                "stepIn" => Some(Step::In),
                "stepOut" => Some(Step::Out),
                _ => None,
            };
            if let Some(s) = step {
                let d = self.dbg.as_mut().unwrap();
                d.stopped.store(false, Ordering::SeqCst);
                d.handles.clear();
                d.step = s;
                if s != Step::Run {
                    let f = d.frames.last().unwrap();
                    d.from = (d.frames.len(), f.last, f.pc);
                }
                d.shared.reply(&req, json!({"allThreadsContinued": false}));
                break;
            }
            let shared = self.dbg.as_ref().unwrap().shared.clone();
            match self.debug_answer(&req, &args) {
                Ok(b) => shared.reply(&req, b),
                Err(e) => shared.fail(&req, &e),
            }
        }
    }

    fn debug_answer(&mut self, req: &Json, args: &Json) -> Result<Json, String> {
        match req["command"].as_str().unwrap_or("") {
            "stackTrace" => Ok(self.stack_trace(args)),
            "scopes" => self.scopes(args),
            "variables" => self.variables(args),
            "evaluate" => self.evaluate(args),
            "l2/bytecode" => self.bytecode(args),
            "exceptionInfo" => match self.dbg.as_ref().unwrap().thrown.clone() {
                Some((v, caught)) => {
                    let text = self.exception_text(&v);
                    let id = text.split(':').next().unwrap_or("").to_string();
                    Ok(json!({"exceptionId": id, "description": text, "breakMode": if caught { "always" } else { "unhandled" }}))
                }
                None => Err("예외가 없습니다".into()),
            },
            other => Err(format!("'{}' 요청은 지원하지 않습니다", other)),
        }
    }
}

// ---------------------------------------------------------------------- running a program
/// The connection to the adapter that started this process.
pub fn take_link() -> Option<TcpStream> {
    let v = std::env::var(LINK_VAR).ok()?;
    // not for the processes this program starts
    std::env::remove_var(LINK_VAR);
    let (port, password) = v.split_once(':')?;
    let mut s = TcpStream::connect(("127.0.0.1", port.parse::<u16>().ok()?)).ok()?;
    let _ = s.set_nodelay(true);
    writeln!(s, "{}", password).ok()?;
    Some(s)
}

fn stop_table(m: &Module) -> Vec<Stop> {
    let mut out = Vec::new();
    for c in &m.chunks {
        let mut last = None;
        for (pc, s) in c.spans.iter().enumerate() {
            if c.stops[pc] == Begin::No || s.line == 0 {
                continue;
            }
            // several statements in a row on one line count as one
            if last != Some((s.file, s.line)) {
                out.push(Stop { file: s.file, line: s.line, chunk: c.id, pc: pc as u32 });
            }
            last = Some((s.file, s.line));
        }
    }
    out
}

/// Runs a compiled program under the debugger. Returns its exit code.
pub fn run(p: &Program, sources: &SourceMap, args: Vec<String>, link: TcpStream) -> i32 {
    let m = crate::bytecode::compile(p);
    let Ok(input) = link.try_clone() else { return 1 };
    let paths = (0..sources.files.len() as u32).map(|i| crate::ide::source_path(sources, i).map(|p| std::path::absolute(&p).unwrap_or(p)).unwrap_or_default()).collect();
    let shared = Arc::new(Shared {
        out: Mutex::new(link),
        stops: stop_table(&m),
        paths,
        library: sources.files.iter().map(|f| f.0.starts_with('<')).collect(),
        by_file: Mutex::new(HashMap::new()),
        by_instruction: Mutex::new(HashMap::new()),
        version: AtomicU64::new(0),
        next_id: AtomicU64::new(0),
        threads: Mutex::new(HashMap::new()),
        exceptions: AtomicU8::new(1),
        start: (Mutex::new(None), Condvar::new()),
    });
    let mut dbg = ThreadDebug::new(shared.clone(), "main");
    let reader = shared.clone();
    std::thread::spawn(move || {
        for line in BufReader::new(input).lines() {
            let Ok(line) = line else { break };
            if let Ok(v) = serde_json::from_str::<Json>(&line) {
                reader.handle(v);
            }
        }
        // the adapter ended without saying so: nobody can continue this program any more
        std::process::exit(1);
    });
    shared.send(json!({"type": "ready"}));
    let mut ready = shared.start.0.lock().unwrap();
    while ready.is_none() {
        ready = shared.start.1.wait(ready).unwrap();
    }
    if *ready == Some(true) {
        dbg.entry = Some(p.main);
    }
    drop(ready);
    crate::vm::run_with(p, &m, args, Some(dbg))
}
