//! Expressions typed in the debugger: watched values, hovers and conditions of breakpoints. They
//! are evaluated directly on the values of a stopped frame, without the type checker: names,
//! fields, elements, operators, and methods of objects and the usual built-in ones.

use crate::ast::{BinOp, ExprKind as A, FStrPart, Item, StmtKind, UnOp};
use crate::types::rt_type;
use crate::vm::Vm;
use l2_runtime::ops::{self, ArithOp, CmpOp};
use l2_runtime::{Builtin, Host, IntTy, Value};

type Res = Result<Value, String>;

fn parse(text: &str) -> Result<crate::ast::Expr, String> {
    let src = format!("function void e() {{\n return ({})\n}}\n", text.replace('\n', " "));
    let toks = crate::lexer::lex(&src, 0).map_err(|d| d.msg)?;
    let file = crate::parser::parse_file(toks, 0).map_err(|d| d.msg)?;
    match file.items.into_iter().next() {
        Some(Item::Function(f)) => match f.body.and_then(|b| b.stmts.into_iter().next()).map(|s| s.kind) {
            Some(StmtKind::Return(Some(e))) => Ok(e),
            _ => Err("식이 아닙니다".into()),
        },
        _ => Err("식이 아닙니다".into()),
    }
}

impl Vm<'_> {
    pub(super) fn debug_eval(&mut self, frame: usize, text: &str) -> Res {
        if text.trim().is_empty() {
            return Err("빈 식입니다".into());
        }
        let e = parse(text)?;
        // code of the program that runs for this does not stop at breakpoints
        self.dbg.as_mut().unwrap().quiet += 1;
        let r = self.ev(frame, &e);
        self.dbg.as_mut().unwrap().quiet -= 1;
        r.map(|v| v.deref())
    }

    fn failed(&mut self, e: crate::interp::Exc) -> String {
        match &e.0 {
            Value::Object(o) => self.obj_to_string(o).unwrap_or_else(|_| "예외".into()),
            _ => "예외".into(),
        }
    }

    fn name(&mut self, frame: usize, n: &str) -> Option<Value> {
        let chunk = self.dbg.as_ref().unwrap().frames[frame].chunk as usize;
        let id = self.visible_locals(frame).into_iter().rev().find(|l| self.p.funcs[chunk].locals[*l as usize].name == n);
        if let Some(l) = id {
            return Some(self.frame_locals(frame)[l as usize].deref());
        }
        if let Some(this) = (n != "this").then(|| self.name(frame, "this")).flatten() {
            if let Some(v) = self.field(&this, n) {
                return Some(v);
            }
        }
        None
    }

    fn field(&self, obj: &Value, n: &str) -> Option<Value> {
        let Value::Object(o) = obj else { return None };
        let i = self.p.classes[o.class as usize].fields.iter().position(|f| f.name == n)?;
        let v = o.fields.borrow().get(i).cloned();
        v
    }

    /// `Class.field`
    fn static_field(&self, class: &str, n: &str) -> Option<Value> {
        let end = format!("{}.{}", class, n);
        let g = self.p.globals.iter().position(|g| g.name == end || g.name.ends_with(&format!(".{}", end)))?;
        let v = self.globals[g].borrow().clone();
        Some(v)
    }

    fn ev(&mut self, frame: usize, e: &crate::ast::Expr) -> Res {
        match &e.kind {
            A::Int(v) => Ok(Value::Int(if IntTy::I32.fits(*v as i128) { IntTy::I32 } else { IntTy::I64 }, *v as i128)),
            A::Float(v) => Ok(Value::Float(l2_runtime::FloatTy::F64, *v)),
            A::Str(s) => Ok(Value::str(s.as_str())),
            A::Bool(b) => Ok(Value::Bool(*b)),
            A::Null => Ok(Value::Null),
            A::This => self.name(frame, "this").ok_or_else(|| "여기에는 this가 없습니다".into()),
            A::Ident(n) => match self.name(frame, n) {
                Some(Value::Void) => Err(format!("'{}'에는 지금 값이 없습니다 (할당 전이거나 이동됨)", n)),
                Some(v) => Ok(v),
                None => Err(format!("'{}'을(를) 찾을 수 없습니다", n)),
            },
            A::FStr(parts) => {
                let mut s = String::new();
                for p in parts {
                    match p {
                        FStrPart::Lit(t) => s.push_str(t),
                        FStrPart::Expr(x) | FStrPart::Fmt { expr: x, .. } => {
                            let v = self.ev(frame, x)?;
                            match ops::to_display(&v, self) {
                                Ok(t) => s.push_str(&t),
                                Err(e) => return Err(self.failed(e)),
                            }
                        }
                    }
                }
                Ok(Value::str(s))
            }
            A::Member(o, n) => {
                if let A::Ident(c) = &o.kind {
                    if self.name(frame, c).is_none() {
                        return self.static_field(c, n).ok_or_else(|| format!("'{}.{}'을(를) 찾을 수 없습니다", c, n));
                    }
                }
                let v = self.ev(frame, o)?.deref();
                self.field(&v, n).ok_or_else(|| format!("{}에는 필드 '{}'이(가) 없습니다", self.debug_show(&v), n))
            }
            A::Index(b, ix) => {
                let mut v = self.ev(frame, b)?.deref();
                for i in ix {
                    let k = self.ev(frame, i)?.deref();
                    v = match (&v, &k) {
                        (Value::Array(a), Value::Int(_, n)) => {
                            let len = a.items.len() as i128;
                            let at = if *n < 0 { *n + len } else { *n };
                            if at < 0 || at >= len {
                                return Err(format!("인덱스 {}이(가) 범위를 벗어났습니다 (길이 {})", n, len));
                            }
                            a.items.get(at as usize)
                        }
                        (Value::Dict(d), k) => {
                            let found = d.entries.iter().map(|(x, y)| (x.clone(), y.clone())).collect::<Vec<_>>();
                            let mut hit = None;
                            for (x, y) in found {
                                if self.compare(CmpOp::Eq, x, k.clone())? {
                                    hit = Some(y);
                                    break;
                                }
                            }
                            hit.ok_or_else(|| format!("키 {}이(가) 없습니다", self.debug_show(k)))?
                        }
                        _ => return Err("배열과 Dictionary만 인덱스로 읽을 수 있습니다".into()),
                    };
                }
                Ok(v)
            }
            A::NonNull(x) => self.ev(frame, x),
            A::Unary(op, x) => {
                let v = self.ev(frame, x)?.deref();
                match (op, &v) {
                    (UnOp::Ref | UnOp::RefMut, _) => Ok(v),
                    (UnOp::Not, Value::Bool(b)) => Ok(Value::Bool(!b)),
                    (UnOp::Neg, Value::Int(..) | Value::Float(..) | Value::Big(_)) => ops::negate(&v, false, self).map_err(|e| self.failed(e)),
                    (UnOp::BitNot, Value::Int(..)) => Ok(ops::bit_not(&v)),
                    _ => Err("연산자를 이 값에 쓸 수 없습니다".into()),
                }
            }
            A::Ternary(c, a, b) => match self.ev(frame, c)? {
                Value::Bool(true) => self.ev(frame, a),
                Value::Bool(false) => self.ev(frame, b),
                _ => Err("조건이 Boolean이 아닙니다".into()),
            },
            A::Coalesce(a, b) => match self.ev(frame, a)?.deref() {
                Value::Null => self.ev(frame, b),
                v => Ok(v),
            },
            A::Binary(op @ (BinOp::And | BinOp::Or), a, b) => match (self.ev(frame, a)?.deref(), op) {
                (Value::Bool(false), BinOp::And) => Ok(Value::Bool(false)),
                (Value::Bool(true), BinOp::Or) => Ok(Value::Bool(true)),
                (Value::Bool(_), _) => match self.ev(frame, b)?.deref() {
                    Value::Bool(v) => Ok(Value::Bool(v)),
                    _ => Err("Boolean이 아닙니다".into()),
                },
                _ => Err("Boolean이 아닙니다".into()),
            },
            A::Binary(op, a, b) => {
                let (x, y) = (self.ev(frame, a)?.deref(), self.ev(frame, b)?.deref());
                self.binary(*op, x, y)
            }
            A::Call(f, args) => {
                let A::Member(o, n) = &f.kind else { return Err("여기서는 메서드만 부를 수 있습니다".into()) };
                let recv = self.ev(frame, o)?.deref();
                let mut xs = Vec::new();
                for a in args {
                    xs.push(self.ev(frame, &a.value)?.deref());
                }
                self.method(recv, n, xs)
            }
            _ => Err("디버거가 계산할 수 없는 식입니다".into()),
        }
    }

    fn compare(&mut self, op: CmpOp, a: Value, b: Value) -> Result<bool, String> {
        let (a, b) = alike(a, b);
        let numbers = |v: &Value| matches!(v, Value::Int(..) | Value::Float(..) | Value::Big(_));
        let orders = (numbers(&a) && numbers(&b)) || matches!((&a, &b), (Value::Str(_), Value::Str(_)) | (Value::Object(_), Value::Object(_)));
        if !matches!(op, CmpOp::Eq | CmpOp::Ne) && !orders {
            return Err("크기를 비교할 수 없는 값입니다".into());
        }
        ops::compare(op, &a, &b, self).map_err(|e| self.failed(e))
    }

    fn binary(&mut self, op: BinOp, a: Value, b: Value) -> Res {
        let cmp = match op {
            BinOp::Eq => Some(CmpOp::Eq),
            BinOp::Ne => Some(CmpOp::Ne),
            BinOp::Lt => Some(CmpOp::Lt),
            BinOp::Gt => Some(CmpOp::Gt),
            BinOp::Le => Some(CmpOp::Le),
            BinOp::Ge => Some(CmpOp::Ge),
            _ => None,
        };
        if let Some(c) = cmp {
            return self.compare(c, a, b).map(Value::Bool);
        }
        if op == BinOp::Add && (matches!(a, Value::Str(_)) || matches!(b, Value::Str(_))) {
            let mut s = String::new();
            for v in [&a, &b] {
                match ops::to_display(v, self) {
                    Ok(t) => s.push_str(&t),
                    Err(e) => return Err(self.failed(e)),
                }
            }
            return Ok(Value::str(s));
        }
        let (a, b) = alike(a, b);
        let whole = matches!((&a, &b), (Value::Int(..), Value::Int(..)) | (Value::Big(_), Value::Big(_)));
        if !(whole || matches!((&a, &b), (Value::Float(..), Value::Float(..)))) {
            return Err(format!("'{}'을(를) 이 값들에 쓸 수 없습니다", op.symbol()));
        }
        let aop = match op {
            BinOp::Add => ArithOp::Add,
            BinOp::Sub => ArithOp::Sub,
            BinOp::Mul => ArithOp::Mul,
            BinOp::Div => ArithOp::Div,
            BinOp::Rem => ArithOp::Rem,
            BinOp::Pow => ArithOp::Pow,
            BinOp::BitAnd if whole => ArithOp::BitAnd,
            BinOp::BitOr if whole => ArithOp::BitOr,
            BinOp::BitXor if whole => ArithOp::BitXor,
            BinOp::Shl if whole => ArithOp::Shl,
            BinOp::Shr if whole => ArithOp::Shr,
            _ => return Err(format!("'{}'을(를) 이 값들에 쓸 수 없습니다", op.symbol())),
        };
        ops::arith(aop, &a, &b, false, self).map_err(|e| self.failed(e))
    }

    fn method(&mut self, recv: Value, n: &str, args: Vec<Value>) -> Res {
        if let Value::Object(o) = &recv {
            let found = self.p.classes[o.class as usize].vtable.iter().find(|(s, _)| {
                let s = &self.p.selectors[**s as usize];
                s.name == n && s.params.len() == args.len()
            });
            if let Some((sel, f)) = found.map(|(s, f)| (*s, *f)) {
                let params = &self.p.selectors[sel as usize].params;
                let args = args.into_iter().zip(params).map(|(v, t)| ops::widen(v, &rt_type(t)));
                let all: Vec<Value> = std::iter::once(recv.clone()).chain(args).collect();
                return self.call(f, all, None).map_err(|e| self.failed(e));
            }
        }
        let size = match &recv {
            Value::Array(a) => Some(a.items.len()),
            Value::Dict(d) => Some(d.entries.len()),
            Value::Str(s) => Some(s.chars().count()),
            _ => None,
        };
        match (n, args.as_slice(), size) {
            ("length", [], Some(k)) => Ok(Value::i64(k as i64)),
            ("isEmpty", [], Some(k)) => Ok(Value::Bool(k == 0)),
            ("toString" | "string", [], _) => l2_runtime::builtins::call(Builtin::ToString, vec![recv], self).map_err(|e| self.failed(e)),
            ("equals", [x], _) => self.compare(CmpOp::Eq, recv, x.clone()).map(Value::Bool),
            ("contains", [x], _) => match (&recv, x) {
                (Value::Str(s), Value::Str(t)) => Ok(Value::Bool(s.contains(t.as_str()))),
                (Value::Array(a), x) => {
                    for i in 0..a.items.len() {
                        if self.compare(CmpOp::Eq, a.items.get(i), x.clone())? {
                            return Ok(Value::Bool(true));
                        }
                    }
                    Ok(Value::Bool(false))
                }
                _ => Err(format!("디버거에서 '{}'을(를) 부를 수 없습니다", n)),
            },
            _ => Err(format!("디버거에서 '{}'을(를) 부를 수 없습니다", n)),
        }
    }
}

/// Gives two numbers the same type, the wider one.
fn alike(a: Value, b: Value) -> (Value, Value) {
    use l2_runtime::{BigInt, FloatTy};
    let float = |v: &Value| match v {
        Value::Int(_, i) => Some(*i as f64),
        Value::Float(_, f) => Some(*f),
        _ => None,
    };
    match (&a, &b) {
        (Value::Int(x, i), Value::Int(y, j)) if x != y => {
            let t = if i.max(j) > &(i64::MAX as i128) { IntTy::U64 } else { IntTy::I64 };
            (Value::Int(t, *i), Value::Int(t, *j))
        }
        (Value::Int(_, i), Value::Big(_)) => (Value::Big(std::rc::Rc::new(BigInt::from_i128(*i))), b),
        (Value::Big(_), Value::Int(_, i)) => {
            let j = Value::Big(std::rc::Rc::new(BigInt::from_i128(*i)));
            (a, j)
        }
        (Value::Float(..), Value::Int(..)) | (Value::Int(..), Value::Float(..)) | (Value::Float(..), Value::Float(..)) => {
            (Value::Float(FloatTy::F64, float(&a).unwrap()), Value::Float(FloatTy::F64, float(&b).unwrap()))
        }
        _ => (a, b),
    }
}
