//! Lint rules: findings about code that compiles but is probably not what was meant - names that
//! are never used, code that never runs, comparisons that are always the same (spec 15.4).
//!
//! Rules about names use the references the checker recorded, so they are applied only to files
//! without errors. `// lint: ignore` (or `// lint: ignore rule-name`) at the end of a line, or
//! alone in the line above it, silences the rules there.

use super::text::{self, is_ident_char};
use super::{IdeRef, SymKind};
use crate::ast::*;
use crate::diag::Span;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq)]
pub struct Lint {
    /// The rule, e.g. `unused-variable`.
    pub rule: &'static str,
    pub line: u32,
    pub col: u32,
    /// In characters.
    pub len: u32,
    pub msg: String,
    /// The marked code has no effect and can be taken out.
    pub unnecessary: bool,
}

/// The rules and what they find, for `lint --rules` and the documentation.
pub const RULES: &[(&str, &str)] = &[
    ("unused-import", "쓰지 않는 using"),
    ("duplicate-import", "같은 별칭의 using이 두 번 있음"),
    ("unused-variable", "읽지 않는 지역 변수"),
    ("unused-private", "쓰지 않는 private 필드와 메서드"),
    ("unused-function", "프로그램 파일 안에서 부르지 않는 함수"),
    ("unreachable-code", "return, throw, break, continue 뒤의 코드"),
    ("constant-condition", "늘 참이거나 거짓인 조건"),
    ("boolean-literal-compare", "true나 false와의 비교"),
    ("self-compare", "같은 식끼리의 비교"),
    ("self-assign", "자기 자신을 대입"),
    ("division-by-zero", "0으로 나누기"),
    ("empty-block", "빈 if, else, for"),
    ("empty-catch", "설명 없이 비어 있는 catch"),
    ("naming", "타입은 대문자로, 변수와 함수는 소문자로 시작"),
];

struct Linter<'a> {
    src: &'a str,
    lines: Vec<Vec<char>>,
    out: Vec<Lint>,
    /// Declarations of local variables: name and place of the statement.
    vars: Vec<(String, Span)>,
    /// Places where a variable is only written to.
    writes: HashSet<(u32, u32)>,
}

pub fn check(file: &FileAst, src: &str, refs: &[IdeRef], clean: bool, program: bool) -> Vec<Lint> {
    let mut l = Linter {
        src,
        lines: src.split('\n').map(|l| l.trim_end_matches('\r').chars().collect()).collect(),
        out: Vec::new(),
        vars: Vec::new(),
        writes: HashSet::new(),
    };
    for it in &file.items {
        l.item(it);
    }
    if clean {
        l.names(file, refs, program);
    }
    let ignored = l.ignored();
    let mut out = l.out;
    out.retain(|x| !ignored.get(&x.line).map(|r| r.is_empty() || r.iter().any(|n| n == x.rule)).unwrap_or(false));
    out.sort_by_key(|x| (x.line, x.col));
    out.dedup_by(|a, b| (a.line, a.col, a.rule) == (b.line, b.col, b.rule));
    out
}

/// Whether evaluating it twice gives the same value and does nothing else.
fn pure(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Ident(_) | ExprKind::This | ExprKind::Int(_) | ExprKind::Str(_) | ExprKind::Bool(_) | ExprKind::Null => true,
        ExprKind::Member(o, _) => pure(o),
        ExprKind::Index(b, ix) => pure(b) && ix.iter().all(pure),
        _ => false,
    }
}

fn same(a: &Expr, b: &Expr) -> bool {
    match (&a.kind, &b.kind) {
        (ExprKind::Ident(x), ExprKind::Ident(y)) => x == y,
        (ExprKind::This, ExprKind::This) => true,
        (ExprKind::Int(x), ExprKind::Int(y)) => x == y,
        (ExprKind::Str(x), ExprKind::Str(y)) => x == y,
        (ExprKind::Member(o, n), ExprKind::Member(p, m)) => n == m && same(o, p),
        (ExprKind::Index(o, x), ExprKind::Index(p, y)) => same(o, p) && x.len() == y.len() && x.iter().zip(y).all(|(a, b)| same(a, b)),
        _ => false,
    }
}

fn leaves(s: &Stmt) -> Option<&'static str> {
    match &s.kind {
        StmtKind::Return(_) => Some("return"),
        StmtKind::Throw(_) => Some("throw"),
        StmtKind::Break => Some("break"),
        StmtKind::Continue => Some("continue"),
        StmtKind::Block(b) => b.stmts.last().and_then(leaves),
        StmtKind::If { then, els: Some(e), .. } => then.stmts.last().and_then(leaves).and(leaves(e)),
        _ => None,
    }
}

impl Linter<'_> {
    fn word_len(&self, line: u32, col: u32) -> u32 {
        let Some(l) = self.lines.get(line.saturating_sub(1) as usize) else { return 1 };
        let c = col.saturating_sub(1) as usize;
        let n = l.iter().skip(c).take_while(|c| is_ident_char(**c)).count();
        n.max(1) as u32
    }

    fn at(&mut self, rule: &'static str, span: Span, msg: String, unnecessary: bool) {
        if span.line > 0 {
            let len = self.word_len(span.line, span.col);
            self.out.push(Lint { rule, line: span.line, col: span.col, len, msg, unnecessary });
        }
    }

    /// Like `at`, for the word `name` at or after `span` in its line.
    fn at_name(&mut self, rule: &'static str, span: Span, name: &str, msg: String, unnecessary: bool) {
        let line = self.lines.get(span.line.saturating_sub(1) as usize);
        let col = line.and_then(|l| text::find_word(l, span.col.saturating_sub(1) as usize, name)).map(|c| c as u32 + 1).unwrap_or(span.col);
        self.at(rule, Span::new(span.file, span.line, col), msg, unnecessary);
    }

    /// Marks the rest of a line, without its comment.
    fn at_rest(&mut self, rule: &'static str, span: Span, msg: String) {
        let line = self.lines.get(span.line.saturating_sub(1) as usize).cloned().unwrap_or_default();
        let from = span.col.saturating_sub(1) as usize;
        let mut end = line.len();
        for i in from..line.len().saturating_sub(1) {
            if line[i] == '/' && line[i + 1] == '/' && !text::in_string_or_comment(&line, i) {
                end = i;
                break;
            }
        }
        while end > from + 1 && line[end - 1].is_whitespace() {
            end -= 1;
        }
        self.out.push(Lint { rule, line: span.line, col: span.col, len: (end.saturating_sub(from)).max(1) as u32, msg, unnecessary: true });
    }

    fn ignored(&self) -> HashMap<u32, Vec<String>> {
        let mut out = HashMap::new();
        for (i, l) in self.src.lines().enumerate() {
            let Some(k) = l.find("// lint: ignore") else { continue };
            let rules: Vec<String> = l[k + "// lint: ignore".len()..].split(|c: char| c == ',' || c.is_whitespace()).filter(|w| !w.is_empty()).map(|w| w.to_string()).collect();
            let alone = l[..k].trim().is_empty();
            out.insert(i as u32 + if alone { 2 } else { 1 }, rules);
        }
        out
    }

    // ------------------------------------------------------------------ declarations
    fn naming(&mut self, what: &str, name: &str, span: Span, upper: bool) {
        let Some(c) = name.trim_start_matches('_').chars().next() else { return };
        if c.is_alphabetic() && (c.is_uppercase() || c.is_lowercase()) && c.is_uppercase() != upper {
            let how = if upper { "대문자" } else { "소문자" };
            self.at_name("naming", span, name, format!("{} 이름 '{}'은(는) {}로 시작하는 것이 관례입니다", what, name, how), false);
        }
    }

    fn item(&mut self, it: &Item) {
        match it {
            Item::Function(f) => self.function(f, "함수"),
            Item::Class(c) => {
                let external = c.kind == ClassKind::Opaque;
                if !external {
                    self.naming("타입", &c.name, c.span, true);
                }
                for f in &c.fields {
                    if let Some(e) = &f.init {
                        self.expr(e);
                    }
                }
                for k in &c.ctors {
                    self.block(&k.body);
                }
                for m in &c.methods {
                    self.function(m, "메서드");
                }
            }
            Item::Interface(d) => {
                self.naming("타입", &d.name, d.span, true);
                for m in &d.methods {
                    self.function(m, "메서드");
                }
            }
            Item::Using(_) => {}
        }
    }

    fn function(&mut self, f: &FuncDecl, what: &str) {
        if f.ext.is_none() && !f.name.starts_with("operator") {
            self.naming(what, &f.name, f.span, false);
        }
        if let Some(b) = &f.body {
            self.block(b);
        }
    }

    // ------------------------------------------------------------------ statements
    fn block(&mut self, b: &Block) {
        self.stmts(&b.stmts);
    }

    fn stmts(&mut self, ss: &[Stmt]) {
        for (i, s) in ss.iter().enumerate() {
            self.stmt(s);
            if let (Some(word), Some(next)) = (leaves(s), ss.get(i + 1)) {
                self.at_rest("unreachable-code", next.span, format!("{} 뒤라서 실행되지 않는 코드입니다", word));
                break;
            }
        }
    }

    /// A block without statements; one with a comment says why.
    fn empty(&self, b: &Block) -> bool {
        if !b.stmts.is_empty() {
            return false;
        }
        match text::block_end(self.src, b.span.line, b.span.col) {
            Some((end, _)) => !(b.span.line as usize - 1..=end as usize).any(|i| self.lines.get(i).map(|l| l.windows(2).any(|w| w == ['/', '/'] || w == ['/', '*'])).unwrap_or(false)),
            None => false,
        }
    }

    fn condition(&mut self, c: &Expr) {
        if let ExprKind::Bool(b) = c.kind {
            self.at("constant-condition", c.span, format!("조건이 늘 {}입니다", if b { "참" } else { "거짓" }), false);
        }
        self.expr(c);
    }

    fn target(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Ident(_) => {
                self.writes.insert((e.span.line, e.span.col));
            }
            _ => self.expr(e),
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            StmtKind::VarDecl { name, init, mods, .. } => {
                if let Some(e) = init {
                    self.expr(e);
                }
                if !mods.immutable {
                    self.naming("변수", name, s.span, false);
                }
                self.vars.push((name.clone(), s.span));
            }
            StmtKind::MultiAssign { targets, value } => {
                self.expr(value);
                for t in targets.iter().flatten() {
                    if let ExprKind::Ident(n) = &t.kind {
                        self.vars.push((n.clone(), t.span));
                    }
                    self.target(t);
                }
            }
            StmtKind::Assign { target, op, value } => {
                self.expr(value);
                self.target(target);
                if op.is_none() && pure(target) && same(target, value) {
                    self.at("self-assign", target.span, "자기 자신을 대입하므로 아무 일도 일어나지 않습니다".into(), false);
                }
            }
            StmtKind::Expr(e) => self.expr(e),
            StmtKind::If { cond, then, els } => {
                self.condition(cond);
                if self.empty(then) {
                    self.at("empty-block", s.span, "빈 if입니다".into(), false);
                }
                self.block(then);
                if let Some(e) = els {
                    if let StmtKind::Block(b) = &e.kind {
                        if self.empty(b) {
                            self.at("empty-block", e.span, "빈 else입니다".into(), true);
                        }
                    }
                    self.stmt(e);
                }
            }
            StmtKind::ForC { init, cond, step, body } => {
                if let Some(i) = init {
                    self.stmt(i);
                }
                if let Some(c) = cond {
                    if matches!(c.kind, ExprKind::Bool(false)) {
                        self.condition(c);
                    } else {
                        self.expr(c);
                    }
                }
                if let Some(x) = step {
                    self.stmt(x);
                }
                if self.empty(body) && step.is_none() {
                    self.at("empty-block", s.span, "빈 for입니다".into(), false);
                }
                self.block(body);
            }
            StmtKind::ForEach { iter, body, .. } => {
                self.expr(iter);
                if self.empty(body) {
                    self.at("empty-block", s.span, "빈 for입니다".into(), false);
                }
                self.block(body);
            }
            StmtKind::Switch { value, cases, .. } => {
                self.expr(value);
                for c in cases {
                    if let Some(e) = &c.cond {
                        self.expr(e);
                    }
                    self.stmts(&c.body);
                }
            }
            StmtKind::Return(Some(e)) | StmtKind::Throw(e) => self.expr(e),
            StmtKind::Try { body, catches, finally } => {
                self.block(body);
                for c in catches {
                    if self.empty(&c.body) {
                        self.at("empty-catch", c.span, "예외를 말없이 삼킵니다. 그래도 되는 이유를 주석으로 남기세요".into(), false);
                    }
                    self.block(&c.body);
                }
                if let Some(f) = finally {
                    self.block(f);
                }
            }
            StmtKind::Block(b) => self.block(b),
            _ => {}
        }
    }

    // ------------------------------------------------------------------ expressions
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Binary(op, a, b) => {
                self.expr(a);
                self.expr(b);
                let compares = matches!(op, BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Gt | BinOp::Le | BinOp::Ge);
                if compares && pure(a) && same(a, b) {
                    self.at("self-compare", e.span, format!("'{}'의 양쪽이 같은 식입니다", op.symbol()), false);
                }
                for x in [a, b] {
                    if let (BinOp::Eq | BinOp::Ne, ExprKind::Bool(v)) = (op, &x.kind) {
                        let hint = if *v == (*op == BinOp::Eq) { "값을 그대로" } else { "not을" };
                        self.at("boolean-literal-compare", x.span, format!("{}와(과) 비교하지 말고 {} 쓰세요", v, hint), false);
                    }
                }
                if matches!(op, BinOp::Div | BinOp::Rem) && matches!(b.kind, ExprKind::Int(0)) {
                    self.at("division-by-zero", b.span, "0으로 나눕니다".into(), false);
                }
            }
            ExprKind::FStr(parts) => self.parts(parts),
            ExprKind::Unary(_, a) | ExprKind::NonNull(a) | ExprKind::Member(a, _) => self.expr(a),
            ExprKind::Ternary(c, a, b) => {
                self.condition(c);
                self.expr(a);
                self.expr(b);
            }
            ExprKind::Coalesce(a, b) => {
                self.expr(a);
                self.expr(b);
            }
            ExprKind::Call(f, args) | ExprKind::New(f, args) => {
                self.expr(f);
                for a in args {
                    self.expr(&a.value);
                }
            }
            ExprKind::Index(b, ix) => {
                self.expr(b);
                ix.iter().for_each(|x| self.expr(x));
            }
            ExprKind::Dict(kv) => kv.iter().for_each(|(k, v)| {
                self.expr(k);
                self.expr(v);
            }),
            ExprKind::Tuple(xs) | ExprKind::ArrayLit(xs) => xs.iter().for_each(|x| self.expr(x)),
            ExprKind::Lambda { body, .. } => match body {
                LambdaBody::Block(b) => self.block(b),
                LambdaBody::Expr(e) => self.expr(e),
            },
            _ => {}
        }
    }

    fn parts(&mut self, ps: &[FStrPart]) {
        for p in ps {
            match p {
                FStrPart::Lit(_) => {}
                FStrPart::Expr(e) => self.expr(e),
                FStrPart::Fmt { expr, spec, .. } => {
                    self.expr(expr);
                    self.parts(spec);
                }
            }
        }
    }

    // ------------------------------------------------------------------ names
    fn names(&mut self, file: &FileAst, refs: &[IdeRef], program: bool) {
        // every place of a name, by where it is declared
        let decl_of = |r: &IdeRef| r.def.as_ref().map(|(s, n)| (s.file, s.line, n.clone()));
        let mut uses: HashMap<(u32, u32, String), Vec<&IdeRef>> = HashMap::new();
        for r in refs {
            if let Some(d) = decl_of(r) {
                uses.entry(d).or_default().push(r);
            }
        }
        // local variables
        for (name, span) in std::mem::take(&mut self.vars) {
            if name.starts_with('_') {
                continue;
            }
            let Some(line) = self.lines.get(span.line as usize - 1) else { continue };
            let Some(col) = text::find_word(line, span.col.saturating_sub(1) as usize, &name).map(|c| c as u32 + 1) else { continue };
            let Some(decl) = refs.iter().find(|r| (r.line, r.col) == (span.line, col) && r.kind == SymKind::Variable) else { continue };
            // not a declaration: a later target of a multiple assignment
            if decl.def.as_ref().map(|d| (d.0.line, d.0.col) != (span.line, col)).unwrap_or(true) || decl.releases {
                continue;
            }
            let others: Vec<&IdeRef> = refs.iter().filter(|r| r.def.as_ref().map(|d| (d.0.line, d.0.col) == (span.line, col) && d.1 == name).unwrap_or(false) && (r.line, r.col) != (span.line, col)).collect();
            if others.is_empty() {
                self.at("unused-variable", Span::new(span.file, span.line, col), format!("변수 '{}'을(를) 쓰지 않습니다", name), true);
            } else if others.iter().all(|r| self.writes.contains(&(r.line, r.col))) {
                self.at("unused-variable", Span::new(span.file, span.line, col), format!("변수 '{}'에 대입만 하고 읽지 않습니다", name), true);
            }
        }
        let used = |span: Span, name: &str| uses.get(&(span.file, span.line, name.to_string())).map(|v| v.iter().any(|r| r.line != span.line)).unwrap_or(false);
        // a name can also be used where the checker records nothing; then it is in the text
        let written = |l: &Self, name: &str, but: u32| l.lines.iter().enumerate().any(|(i, x)| i as u32 + 1 != but && text::find_word(x, 0, name).is_some());
        let mut found: Vec<(&'static str, Span, String, String)> = Vec::new();
        for it in &file.items {
            match it {
                Item::Class(c) if c.type_params.is_empty() => {
                    for f in &c.fields {
                        let kept = f.mods.access != Access::Private || f.mods.getter || f.mods.setter.is_some() || f.mods.json.is_some();
                        if !kept && !used(f.span, &f.name) && !written(self, &f.name, f.span.line) {
                            found.push(("unused-private", f.span, f.name.clone(), format!("private 필드 '{}'을(를) 쓰지 않습니다", f.name)));
                        }
                    }
                    for m in &c.methods {
                        if m.mods.access == Access::Private && !m.name.starts_with("operator") && !used(m.span, &m.name) && !written(self, &m.name, m.span.line) {
                            found.push(("unused-private", m.span, m.name.clone(), format!("private 메서드 '{}'을(를) 부르지 않습니다", m.name)));
                        }
                    }
                }
                Item::Function(f)
                    if program
                        && f.name != "main"
                        && f.ext.is_none()
                        && f.mods.access != Access::Public
                        && !used(f.span, &f.name)
                        && !written(self, &f.name, f.span.line) =>
                {
                    found.push(("unused-function", f.span, f.name.clone(), format!("함수 '{}'을(를) 부르지 않습니다", f.name)));
                }
                _ => {}
            }
        }
        // imports
        let mut seen: HashSet<String> = HashSet::new();
        for it in &file.items {
            let Item::Using(u) = it else { continue };
            if u.wildcard {
                continue;
            }
            let name = u.alias.clone().unwrap_or_else(|| u.path.rsplit('.').next().unwrap_or(&u.path).to_string());
            if !seen.insert(name.clone()) {
                found.push(("duplicate-import", u.span, name.clone(), format!("'{}'은(는) 이미 위에서 가져왔습니다", name)));
                continue;
            }
            let named = refs.iter().any(|r| {
                r.line != u.span.line && {
                    let l = &self.lines[r.line as usize - 1];
                    let s = r.col as usize - 1;
                    l.iter().skip(s).take(r.len as usize).collect::<String>() == name
                }
            });
            if !named && !written(self, &name, u.span.line) {
                found.push(("unused-import", u.span, name.clone(), format!("'{}'을(를) 가져오고 쓰지 않습니다", name)));
            }
        }
        // members the compiler made have no name in the text
        found.retain(|(_, span, name, _)| self.lines.get(span.line as usize - 1).map(|l| text::find_word(l, 0, name).is_some()).unwrap_or(false));
        for (rule, span, name, msg) in found {
            if rule.ends_with("import") {
                self.at_rest(rule, span, msg);
            } else {
                self.at_name(rule, span, &name, msg, true);
            }
        }
    }
}
