//! The debugger (spec 15.5), used the way an editor does: `language-2 dap` with messages of the
//! Debug Adapter Protocol.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

const SRC: &str = r#"@using sdk 1
using stdio as stdio
using system.*

public class Point {
    public Int64 x = 0
    public Int64 y = 0
    public Point(Int64 x, Int64 y) {
        this.x = x
        this.y = y
    }
    public function Int64 sum() {
        return x + y
    }
}

function Int64 add(Int64 a, Int64 b) {
    Int64 total = a + b
    return total
}

function void fail(Int64 n) {
    if (n > 1) {
        throw IllegalStateException("too big")
    }
}

function void main(String[] args) {
    Int64 sum = 0
    for (Int64 i = 0; i < 4; i += 1) {
        sum = add(sum, i)
    }
    Point p = new Point(3, 4)
    String[] names = ["a", "b"]
    Dictionary[String, Int64] ages = {"kim": 3}
    Int64[] doubled = names.map((n) -> n.length() * 2)
    stdio.println(f"{sum} {p.sum()} {names} {ages} {doubled} {args}")
    try {
        fail(5)
    } catch (IllegalStateException e) {
        stdio.println("caught")
    }
    String line = stdio.read("name? ")
    stdio.println("hello " + line)
    fail(9)
}
"#;

fn line_of(needle: &str) -> u64 {
    SRC.lines().position(|l| l.contains(needle)).unwrap_or_else(|| panic!("{}", needle)) as u64 + 1
}

struct Client {
    child: Child,
    input: ChildStdin,
    rx: Receiver<Value>,
    seq: i64,
    /// Events that were passed over while waiting for something else.
    events: Vec<Value>,
    output: String,
    file: PathBuf,
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(self.file.parent().unwrap());
    }
}

impl Client {
    fn new(name: &str, src: &str) -> Client {
        let dir = std::env::temp_dir().join(format!("l2-debug-{}-{}", name, std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("main.l2");
        std::fs::write(&file, src).unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_language-2")).arg("dap").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let mut out = BufReader::new(child.stdout.take().unwrap());
        let (tx, rx) = channel();
        std::thread::spawn(move || loop {
            let mut len = 0;
            loop {
                let mut l = String::new();
                if out.read_line(&mut l).unwrap_or(0) == 0 {
                    return;
                }
                if l.trim().is_empty() {
                    break;
                }
                if let Some(n) = l.strip_prefix("Content-Length:") {
                    len = n.trim().parse().unwrap();
                }
            }
            let mut b = vec![0; len];
            if out.read_exact(&mut b).is_err() || tx.send(serde_json::from_slice(&b).unwrap()).is_err() {
                return;
            }
        });
        Client { input: child.stdin.take().unwrap(), child, rx, seq: 0, events: Vec::new(), output: String::new(), file }
    }

    fn next(&mut self) -> Value {
        let v = self.rx.recv_timeout(Duration::from_secs(20)).expect("an answer of the debugger");
        if v["event"] == "output" {
            self.output.push_str(v["body"]["output"].as_str().unwrap());
        }
        v
    }

    fn ask(&mut self, command: &str, arguments: Value) -> Value {
        self.seq += 1;
        let body = json!({"seq": self.seq, "type": "request", "command": command, "arguments": arguments}).to_string();
        write!(self.input, "Content-Length: {}\r\n\r\n{}", body.len(), body).unwrap();
        self.input.flush().unwrap();
        loop {
            let v = self.next();
            if v["type"] == "response" && v["request_seq"] == self.seq {
                return v;
            }
            self.events.push(v);
        }
    }

    fn ok(&mut self, command: &str, arguments: Value) -> Value {
        let r = self.ask(command, arguments);
        assert_eq!(r["success"], true, "{}: {}", command, r);
        r["body"].clone()
    }

    fn event(&mut self, name: &str) -> Value {
        if let Some(i) = self.events.iter().position(|e| e["event"] == name) {
            return self.events.remove(i)["body"].clone();
        }
        loop {
            let v = self.next();
            if v["event"] == name {
                return v["body"].clone();
            }
            self.events.push(v);
        }
    }

    /// Starts the program with breakpoints on `lines` (each a line, or an object).
    fn start(&mut self, lines: Vec<Value>, filters: &[&str], entry: bool) -> Value {
        self.ok("initialize", json!({"adapterID": "l2"}));
        let file = self.file.display().to_string();
        self.ok("launch", json!({"program": file, "args": ["one"], "stopOnEntry": entry}));
        self.event("initialized");
        let b = self.ok("setBreakpoints", json!({"source": {"path": file}, "breakpoints": lines}));
        self.ok("setExceptionBreakpoints", json!({"filters": filters}));
        self.ok("configurationDone", json!({}));
        b
    }

    /// Waits for a stop; returns its reason and the lines of the frames, innermost first.
    fn stop(&mut self) -> (String, Vec<(String, u64)>) {
        let e = self.event("stopped");
        let t = e["threadId"].clone();
        let s = self.ok("stackTrace", json!({"threadId": t}));
        let frames = s["stackFrames"].as_array().unwrap().iter().map(|f| (f["name"].as_str().unwrap().to_string(), f["line"].as_u64().unwrap())).collect();
        (e["reason"].as_str().unwrap().to_string(), frames)
    }

    fn at(&mut self) -> u64 {
        self.stop().1[0].1
    }

    fn frame(&mut self) -> i64 {
        self.ok("stackTrace", json!({"threadId": 1}))["stackFrames"][0]["id"].as_i64().unwrap()
    }

    fn locals(&mut self) -> Vec<(String, String, String)> {
        let f = self.frame();
        let s = self.ok("scopes", json!({"frameId": f}));
        self.children(&s["scopes"][0]["variablesReference"])
    }

    fn children(&mut self, r: &Value) -> Vec<(String, String, String)> {
        let v = self.ok("variables", json!({"variablesReference": r}));
        let text = |x: &Value| x.as_str().unwrap_or("").to_string();
        v["variables"].as_array().unwrap().iter().map(|x| (text(&x["name"]), text(&x["value"]), text(&x["type"]))).collect()
    }

    fn eval(&mut self, e: &str) -> String {
        let f = self.frame();
        let r = self.ask("evaluate", json!({"frameId": f, "expression": e}));
        r["body"]["result"].as_str().or(r["message"].as_str()).unwrap().to_string()
    }

    fn go(&mut self, command: &str) {
        self.ok(command, json!({"threadId": 1}));
    }
}

fn three(a: &str, b: &str, c: &str) -> (String, String, String) {
    (a.into(), b.into(), c.into())
}

#[test]
fn breakpoints_and_steps() {
    let mut c = Client::new("steps", SRC);
    let sum = line_of("sum = add");
    // the second one stands on a comment-like line without code and moves down
    let b = c.start(vec![json!({"line": sum}), json!({"line": line_of("function Int64 add")}), json!({"line": 999})], &["uncaught"], false);
    assert_eq!((&b["breakpoints"][0]["verified"], &b["breakpoints"][1]["line"], &b["breakpoints"][2]["verified"]), (&json!(true), &json!(line_of("Int64 total")), &json!(false)));
    let (why, frames) = c.stop();
    assert_eq!((why.as_str(), frames), ("breakpoint", vec![("main".to_string(), sum)]));
    // the loop variable is there, what comes later is not
    assert_eq!(c.locals(), vec![three("args", "[\"one\"]", "String[]"), three("sum", "0", "Int64"), three("i", "0", "Int64")]);
    // into the call (which also has a breakpoint), over its statements, back out
    c.go("stepIn");
    assert_eq!(c.stop().1, vec![("add".to_string(), line_of("Int64 total")), ("main".to_string(), sum)]);
    c.go("next");
    assert_eq!(c.at(), line_of("return total"));
    assert_eq!(c.locals(), vec![three("a", "0", "Int64"), three("b", "0", "Int64"), three("total", "0", "Int64")]);
    c.go("stepOut");
    assert_eq!(c.at(), sum);
    // the header of the loop, then its body again: `next` does not go into `add`
    c.ok("setBreakpoints", json!({"source": {"path": c.file.display().to_string()}, "breakpoints": []}));
    c.go("next");
    assert_eq!(c.at(), line_of("for (Int64 i"));
    c.go("next");
    assert_eq!(c.at(), sum);
    assert_eq!(c.eval("i"), "1");
    c.go("next");
    assert_eq!(c.at(), line_of("for (Int64 i"));
    // a step into code of the standard library's kind (a generated constructor call) stays in ours
    c.ok("setBreakpoints", json!({"source": {"path": c.file.display().to_string()}, "breakpoints": [{"line": line_of("Int64[] doubled")}]}));
    c.go("continue");
    assert_eq!(c.at(), line_of("Int64[] doubled"));
    c.go("stepIn");
    let (_, f) = c.stop();
    assert_eq!((f[0].1, f[1].0.as_str()), (line_of("Int64[] doubled"), "main"), "{:?}", f);
}

#[test]
fn values_and_expressions() {
    let mut c = Client::new("values", SRC);
    c.start(vec![json!({"line": line_of("stdio.println(f\"{sum}")})], &["uncaught"], false);
    assert_eq!(c.at(), line_of("stdio.println(f\"{sum}"));
    let l = c.locals();
    assert!(l.contains(&three("p", "Point(x=3, y=4)", "Point")), "{:?}", l);
    assert!(l.contains(&three("ages", "{\"kim\": 3}", "Dictionary[String, Int64]")), "{:?}", l);
    assert!(l.contains(&three("doubled", "[2, 2]", "Int64[]")), "{:?}", l);
    // the parts of a value
    let f = c.frame();
    let p = c.ok("evaluate", json!({"frameId": f, "expression": "p"}));
    assert_eq!(c.children(&p["variablesReference"]), vec![three("x", "3", "Int64"), three("y", "4", "Int64")]);
    for (e, want) in [
        ("sum + 1", "7"),
        ("p.x * p.y", "12"),
        ("p.sum() == 7 and names.length() == 2", "true"),
        ("names[-1]", "\"b\""),
        ("ages[\"kim\"]", "3"),
        ("sum / 4.0", "1.5"),
        ("sum > 3 ? \"big\" : \"small\"", "\"big\""),
        ("f\"<{sum}>\"", "\"<6>\""),
        ("names.contains(\"a\")", "true"),
        ("nothing", "'nothing'을(를) 찾을 수 없습니다"),
        ("names[7]", "인덱스 7이(가) 범위를 벗어났습니다 (길이 2)"),
        ("sum +", "expected an expression, found ')'"),
        ("sum / 0", "ArithmeticException: / by zero"),
        ("p < 3", "크기를 비교할 수 없는 값입니다"),
    ] {
        assert_eq!(c.eval(e), want, "{}", e);
    }
}

#[test]
fn conditions_logs_and_exceptions() {
    let mut c = Client::new("conditions", SRC);
    c.start(
        vec![json!({"line": line_of("sum = add"), "condition": "i == 2"}), json!({"line": line_of("return total"), "logMessage": "total={total}"})],
        &["all"],
        false,
    );
    assert_eq!(c.at(), line_of("sum = add"));
    assert_eq!(c.eval("i"), "2");
    assert!(c.output.contains("total=0\ntotal=1\n"), "{:?}", c.output);
    c.go("continue");
    // a caught exception, because all were asked for
    let e = c.event("stopped");
    assert_eq!((e["reason"].as_str().unwrap(), e["text"].as_str().unwrap()), ("exception", "IllegalStateException: too big"));
    assert_eq!(c.eval("n"), "5");
    // from now on only the ones nobody catches; input goes to the program
    c.ok("setExceptionBreakpoints", json!({"filters": ["uncaught"]}));
    c.go("continue");
    c.ok("l2/input", json!({"text": "dana\n"}));
    let (why, frames) = c.stop();
    assert_eq!((why.as_str(), frames[1].1), ("exception", line_of("fail(9)")));
    assert_eq!(c.eval("n"), "9");
    c.go("continue");
    assert_eq!(c.event("exited")["exitCode"], 1);
    c.event("terminated");
    assert!(c.output.contains("6 7 [\"a\", \"b\"]") && c.output.contains("caught\n") && c.output.contains("hello dana\n"), "{}", c.output);
    assert!(c.output.contains("Exception in thread \"main\" IllegalStateException: too big"), "{}", c.output);
}

#[test]
fn bytecode_steps() {
    let mut c = Client::new("bytecode", SRC);
    c.start(vec![], &[], true);
    assert_eq!(c.stop(), ("entry".to_string(), vec![("main".to_string(), line_of("Int64 sum = 0"))]));
    c.ok("setBreakpoints", json!({"source": {"path": c.file.display().to_string()}, "breakpoints": [{"line": line_of("Int64 total")}]}));
    c.go("continue");
    c.stop();
    c.go("continue");
    c.stop();
    let step = |c: &mut Client| {
        c.ok("next", json!({"threadId": 1, "granularity": "instruction"}));
        c.stop();
        let f = c.frame();
        c.ok("l2/bytecode", json!({"frameId": f}))
    };
    let ops = |b: &Value| b["instructions"][b["pc"].as_u64().unwrap() as usize]["op"].as_str().unwrap().split('(').next().unwrap().to_string();
    let stack = |b: &Value| b["stack"].as_array().unwrap().iter().map(|v| v["value"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    // a = 0, b = 1: load both, add, store
    let b = step(&mut c);
    assert_eq!((ops(&b).as_str(), stack(&b), b["name"].as_str().unwrap()), ("LoadLocal", vec!["0".to_string()], "add"));
    let b = step(&mut c);
    assert_eq!((ops(&b).as_str(), stack(&b)), ("Arith", vec!["0".to_string(), "1".to_string()]));
    let b = step(&mut c);
    assert_eq!((ops(&b).as_str(), stack(&b)), ("InitLocal", vec!["1".to_string()]));
    // a breakpoint on an instruction of this function
    c.ok("setBreakpoints", json!({"source": {"path": c.file.display().to_string()}, "breakpoints": []}));
    let at = b["instructions"].as_array().unwrap().iter().find(|i| i["op"].as_str().unwrap().starts_with("Arith")).unwrap()["pc"].clone();
    c.ok("l2/setInstructionBreakpoints", json!({"breakpoints": [{"chunk": b["chunk"], "pc": at}]}));
    c.go("continue");
    assert_eq!(c.stop().0, "instruction breakpoint");
    let f = c.frame();
    let b = c.ok("l2/bytecode", json!({"frameId": f}));
    assert_eq!(stack(&b), ["1", "2"]);
}

#[test]
fn threads_and_pause() {
    let src = r#"@using sdk 1
using stdio as stdio
using system.*

function Int64 work(Int64 n) {
    Int64 k = n * 2
    return k
}

function void main() {
    Thread t = Thread.start("helper", move () -> {
        Int64 r = work(21)
        stdio.println(f"{r}")
    })
    t.join()
    Int64 n = 0
    for (;;) {
        n += 1
    }
}
"#;
    let mut c = Client::new("threads", src);
    c.start(vec![json!({"line": 6})], &["uncaught"], false);
    let e = c.event("stopped");
    let t = e["threadId"].as_i64().unwrap();
    assert_ne!(t, 1);
    let ts = c.ok("threads", json!({}));
    assert!(ts["threads"].as_array().unwrap().iter().any(|x| x["name"] == "helper" && x["id"] == t), "{}", ts);
    let s = c.ok("stackTrace", json!({"threadId": t}));
    assert_eq!(s["stackFrames"][0]["name"], "work");
    // the other thread is running (it waits in join)
    assert_eq!(c.ask("stackTrace", json!({"threadId": 1}))["success"], false);
    c.ok("continue", json!({"threadId": t}));
    // an endless loop can be paused, looked at and ended
    while !c.output.contains("42") {
        c.next();
    }
    std::thread::sleep(Duration::from_millis(100));
    c.ok("pause", json!({"threadId": 1}));
    assert_eq!(c.stop().0, "pause");
    assert!(c.eval("n").parse::<i64>().unwrap() > 0);
    c.ok("terminate", json!({}));
    c.event("terminated");
}

#[test]
fn programs_that_do_not_compile() {
    let mut c = Client::new("broken", "@using sdk 1\nfunction void main() {\n    Int64 x = \"a\"\n}\n");
    c.ok("initialize", json!({}));
    let file = c.file.display().to_string();
    assert_eq!(c.ask("launch", json!({"program": file}))["success"], false);
    c.event("terminated");
    assert!(c.output.contains("main.l2:3:"), "{}", c.output);
}
