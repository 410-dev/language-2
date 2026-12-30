//! Frames, variables, the operand stack and the bytecode of a stopped thread.

use super::PER_THREAD;
use crate::bytecode::describe;
use crate::types::{ClassId, Type};
use crate::vm::Vm;
use l2_runtime::Value;
use serde_json::{json, Value as Json};

/// At most this many children of a value are listed at once.
const PAGE: usize = 200;

/// What a variable reference stands for.
#[derive(Clone)]
pub(super) enum Node {
    Locals(usize),
    Statics,
    Value(Value),
}

fn quoted(s: &str) -> String {
    let short: String = s.chars().take(300).collect();
    let mut q = format!("{:?}", short);
    if short.len() < s.len() {
        q.push('…');
    }
    q
}

impl Vm<'_> {
    fn thread_base(&self) -> i64 {
        self.dbg.as_ref().unwrap().id * PER_THREAD
    }

    fn handle(&mut self, n: Node) -> i64 {
        let base = self.thread_base();
        let h = &mut self.dbg.as_mut().unwrap().handles;
        h.push(n);
        base + h.len() as i64
    }

    fn frame_index(&self, args: &Json) -> Result<usize, String> {
        let i = args["frameId"].as_i64().map(|f| (f - self.thread_base()) as usize).unwrap_or(self.dbg.as_ref().unwrap().frames.len() - 1);
        if i < self.dbg.as_ref().unwrap().frames.len() {
            Ok(i)
        } else {
            Err("그런 프레임이 없습니다".into())
        }
    }

    /// The locals of a frame.
    pub(super) fn frame_locals(&self, i: usize) -> &[Value] {
        // SAFETY: see `Frame`: the storage belongs to a call of `run` that is still active, and
        // nothing writes to it while this thread answers the debugger.
        unsafe { &*self.dbg.as_ref().unwrap().frames[i].locals }
    }

    fn frame_stack(&self, i: usize) -> &[Value] {
        let s = self.dbg.as_ref().unwrap().frames[i].stack;
        if s.is_null() {
            return &[];
        }
        // SAFETY: as above.
        unsafe { (*s).as_slice() }
    }

    /// The locals that can be seen at the current instruction of a frame, outermost first.
    pub(super) fn visible_locals(&self, i: usize) -> Vec<u32> {
        let f = &self.dbg.as_ref().unwrap().frames[i];
        let c = &self.m.chunks[f.chunk as usize];
        let names = &self.p.funcs[f.chunk as usize].locals;
        let mut out: Vec<(u32, u32)> = c
            .scopes
            .iter()
            .filter(|(l, a, b)| (*a..*b).contains(&f.pc) && !names[*l as usize].name.starts_with('$') && names[*l as usize].name != "_")
            .map(|(l, a, _)| (*a, *l))
            .collect();
        out.sort();
        out.dedup();
        out.into_iter().map(|x| x.1).collect()
    }

    // ------------------------------------------------------------------ requests
    pub(super) fn stack_trace(&self, args: &Json) -> Json {
        let d = self.dbg.as_ref().unwrap();
        let total = d.frames.len();
        let from = args["startFrame"].as_u64().unwrap_or(0) as usize;
        let n = args["levels"].as_u64().filter(|n| *n > 0).unwrap_or(200) as usize;
        let mut out = Vec::new();
        for i in (0..total).rev().skip(from).take(n) {
            let f = &d.frames[i];
            let c = &self.m.chunks[f.chunk as usize];
            let func = &self.p.funcs[f.chunk as usize];
            let span = c.spans.get(f.pc as usize).copied().unwrap_or(func.span);
            let name = match func.this_class {
                Some(k) => format!("{}.{}", self.p.classes[k as usize].name, func.name),
                None => func.name.clone(),
            };
            let mut v = json!({"id": self.thread_base() + i as i64, "name": name, "line": span.line, "column": span.col.max(1), "chunk": f.chunk, "pc": f.pc});
            if let Some(p) = d.shared.paths.get(span.file as usize).filter(|_| span.line > 0) {
                v["source"] = json!({"name": p.file_name().map(|n| n.to_string_lossy().to_string()), "path": p.display().to_string()});
            }
            if d.is_library(c, f.pc) {
                v["presentationHint"] = json!("subtle");
            }
            out.push(v);
        }
        json!({"stackFrames": out, "totalFrames": total})
    }

    pub(super) fn scopes(&mut self, args: &Json) -> Result<Json, String> {
        let i = self.frame_index(args)?;
        let locals = self.handle(Node::Locals(i));
        let statics = self.handle(Node::Statics);
        Ok(json!({"scopes": [
            {"name": "지역 변수", "presentationHint": "locals", "variablesReference": locals, "expensive": false},
            {"name": "정적 필드", "variablesReference": statics, "expensive": true},
        ]}))
    }

    pub(super) fn variables(&mut self, args: &Json) -> Result<Json, String> {
        let k = (args["variablesReference"].as_i64().unwrap_or(0) - self.thread_base() - 1) as usize;
        let Some(node) = self.dbg.as_ref().unwrap().handles.get(k).cloned() else { return Err("오래된 변수 참조입니다".into()) };
        let from = args["start"].as_u64().unwrap_or(0) as usize;
        let count = args["count"].as_u64().filter(|n| *n > 0).unwrap_or(PAGE as u64) as usize;
        let mut out = Vec::new();
        match node {
            Node::Locals(i) => {
                let chunk = self.dbg.as_ref().unwrap().frames[i].chunk as usize;
                for l in self.visible_locals(i) {
                    let info = &self.p.funcs[chunk].locals[l as usize];
                    let v = self.frame_locals(i)[l as usize].clone();
                    let (name, ty) = (info.name.clone(), self.p.type_name(&info.ty));
                    out.push(self.variable(&name, &v, Some(ty)));
                }
            }
            Node::Statics => {
                for (g, info) in self.p.globals.iter().enumerate() {
                    let v = self.globals[g].borrow().clone();
                    // enum values describe themselves, and the library's constants are of no interest
                    let own = !matches!(&info.ty, Type::Class(c) if self.p.classes[*c as usize].is_enum);
                    let library = info.name.contains('.') && crate::driver::STDLIB.iter().any(|(m, _)| info.name.starts_with(m));
                    if !v.is_void() && own && !library {
                        let ty = self.p.type_name(&info.ty);
                        out.push(self.variable(&info.name, &v, Some(ty)));
                    }
                }
            }
            Node::Value(v) => {
                let all = self.children(&v, from, count);
                let total = self.child_count(&v);
                for (n, x, ty) in all {
                    out.push(self.variable(&n, &x, ty));
                }
                if args["count"].is_null() && total > PAGE {
                    out.push(json!({"name": "…", "value": format!("외 {}개", total - PAGE), "variablesReference": 0}));
                }
            }
        }
        Ok(json!({"variables": out}))
    }

    pub(super) fn evaluate(&mut self, args: &Json) -> Result<Json, String> {
        let i = self.frame_index(args)?;
        let v = self.debug_eval(i, args["expression"].as_str().unwrap_or(""))?;
        let x = self.variable("", &v, None);
        Ok(json!({"result": x["value"], "type": x["type"], "variablesReference": x["variablesReference"]}))
    }

    /// The instructions of a frame's function, and its operand stack.
    pub(super) fn bytecode(&mut self, args: &Json) -> Result<Json, String> {
        let i = self.frame_index(args)?;
        let f = &self.dbg.as_ref().unwrap().frames[i];
        let (chunk, pc) = (f.chunk, f.pc);
        let c = &self.m.chunks[chunk as usize];
        let code: Vec<Json> = c
            .code
            .iter()
            .enumerate()
            .map(|(k, op)| json!({"pc": k, "op": format!("{:?}", op), "note": describe(self.p, c, op).chars().take(120).collect::<String>(), "line": c.spans[k].line}))
            .collect();
        let handlers: Vec<Json> = c.handlers.iter().map(|h| json!({"start": h.start, "end": h.end, "target": h.target})).collect();
        let stack: Vec<Value> = self.frame_stack(i).to_vec();
        let stack: Vec<Json> = stack.iter().enumerate().map(|(k, v)| self.variable(&format!("{}", k), v, None)).collect();
        Ok(json!({"name": c.name, "chunk": chunk, "pc": pc, "locals": c.nlocals, "instructions": code, "handlers": handlers, "stack": stack}))
    }

    // ------------------------------------------------------------------ values
    fn variable(&mut self, name: &str, v: &Value, ty: Option<String>) -> Json {
        let shown = self.debug_show(v);
        let ty = ty.unwrap_or_else(|| self.value_type(v));
        let mut out = json!({"name": name, "value": shown, "type": ty, "variablesReference": 0});
        let n = self.child_count(v);
        if n > 0 {
            out["variablesReference"] = json!(self.handle(Node::Value(v.deref())));
            if matches!(v.deref(), Value::Array(_)) {
                out["indexedVariables"] = json!(n);
            }
        }
        out
    }

    pub(super) fn class_name_of(&self, c: ClassId) -> String {
        crate::check::ide::short_name(&self.p.classes[c as usize].name)
    }

    fn value_type(&self, v: &Value) -> String {
        match v {
            Value::Object(o) => self.class_name_of(o.class),
            Value::Ref(r) => format!("&{}", self.value_type(&r.get())),
            v => v.type_name(),
        }
    }

    fn child_count(&self, v: &Value) -> usize {
        match v.deref() {
            Value::Array(a) => a.items.len(),
            Value::Dict(d) => d.entries.len(),
            Value::Tuple(t) => t.len(),
            Value::Closure(c) => c.captures.len(),
            Value::Object(o) if !self.p.classes[o.class as usize].is_enum => o.fields.borrow().len(),
            _ => 0,
        }
    }

    fn children(&self, v: &Value, from: usize, count: usize) -> Vec<(String, Value, Option<String>)> {
        let page = |n: usize| (from..n).take(count);
        match v.deref() {
            Value::Array(a) => page(a.items.len()).map(|i| (format!("[{}]", i), a.items.get(i), None)).collect(),
            Value::Dict(d) => page(d.entries.len()).map(|i| (format!("[{}]", self.debug_show(&d.entries[i].0)), d.entries[i].1.clone(), None)).collect(),
            Value::Tuple(t) => t.iter().enumerate().map(|(i, x)| (format!("{}", i), x.clone(), None)).collect(),
            Value::Closure(c) => {
                let f = &self.p.funcs[c.func];
                f.captures.iter().zip(&c.captures).map(|(k, x)| (f.locals[k.inner as usize].name.clone(), x.clone(), None)).collect()
            }
            Value::Object(o) => {
                let fs = &self.p.classes[o.class as usize].fields;
                fs.iter().zip(o.fields.borrow().iter()).map(|(f, x)| (f.name.clone(), x.clone(), Some(self.p.type_name(&f.ty)))).collect()
            }
            _ => Vec::new(),
        }
    }

    /// A value on one line, without running any code of the program.
    pub(super) fn debug_show(&self, v: &Value) -> String {
        self.show(v, 0)
    }

    fn show(&self, v: &Value, depth: u32) -> String {
        let list = |xs: Vec<String>, n: usize| {
            let more = if n > xs.len() { ", …" } else { "" };
            format!("{}{}", xs.join(", "), more)
        };
        match v {
            Value::Void => "<값 없음>".into(), // not assigned yet, or moved away
            Value::Null => "null".into(),
            Value::Bool(b) => b.to_string(),
            Value::Int(_, i) => i.to_string(),
            Value::Str(s) => quoted(s),
            Value::Ref(r) => self.show(&r.get(), depth),
            Value::Array(a) => {
                let n = a.items.len();
                if depth > 1 && n > 0 {
                    return format!("[…{}개]", n);
                }
                format!("[{}]", list((0..n.min(8)).map(|i| self.show(&a.items.get(i), depth + 1)).collect(), n))
            }
            Value::Dict(d) => {
                let n = d.entries.len();
                if depth > 1 && n > 0 {
                    return format!("{{…{}개}}", n);
                }
                format!("{{{}}}", list(d.entries.iter().take(8).map(|(k, x)| format!("{}: {}", self.show(k, depth + 1), self.show(x, depth + 1))).collect(), n))
            }
            Value::Tuple(t) => format!("({})", t.iter().map(|x| self.show(x, depth + 1)).collect::<Vec<_>>().join(", ")),
            Value::Object(o) => {
                let ci = &self.p.classes[o.class as usize];
                let name = self.class_name_of(o.class);
                if ci.is_enum {
                    let value = self.p.globals.iter().enumerate().find(|(g, _)| matches!(&*self.globals[*g].borrow(), Value::Object(x) if std::rc::Rc::ptr_eq(x, o))).map(|(_, g)| g.name.rsplit('.').next().unwrap_or("").to_string());
                    return format!("{}.{}", name, value.unwrap_or_default());
                }
                if o.freed.get() {
                    return format!("{} <해제됨>", name);
                }
                let fields = o.fields.borrow();
                if depth > 0 || fields.is_empty() {
                    return name;
                }
                format!("{}({})", name, list(ci.fields.iter().zip(fields.iter()).take(5).map(|(f, x)| format!("{}={}", f.name, self.show(x, depth + 1))).collect(), fields.len()))
            }
            Value::Closure(c) => format!("<{}>", self.p.funcs[c.func].name.trim_matches(['<', '>'])),
            Value::Handle(h) => format!("<{}>", h.kind()),
            Value::Big(b) => b.to_string(),
            Value::Float(t, x) => l2_runtime::ops::fmt_float(*t, *x),
            Value::Raw(_) => "<raw>".into(),
        }
    }
}
