//! `extern "C"` functions (spec 17): C type codes and the bodies that make the calls.

use super::*;
use crate::ast::ClassKind;
use crate::hir::{Expr as HExpr, ExprKind as H, Stmt as HStmt};
use l2_runtime::{Builtin, IntTy};

/// C types whose size depends on the platform: name in `extern` signatures, type, code.
const C_NAMES: &[(&str, &str, &str)] = &[("CLong", "Int64", "l"), ("CULong", "UInt64", "L"), ("CSize", "UInt64", "z")];

fn c_name(t: &TypeExpr) -> Option<(&'static str, &'static str)> {
    match t {
        TypeExpr::Named { name, args, .. } if args.is_empty() => C_NAMES.iter().find(|c| c.0 == name).map(|c| (c.1, c.2)),
        _ => None,
    }
}

/// Replaces `CLong` etc. by the language's type.
fn plain(t: &TypeExpr) -> TypeExpr {
    if let (Some((n, _)), TypeExpr::Named { span, .. }) = (c_name(t), t) {
        return TypeExpr::named(n, *span);
    }
    match t {
        TypeExpr::Ref { mutable, inner } => TypeExpr::Ref { mutable: *mutable, inner: Box::new(plain(inner)) },
        t => t.clone(),
    }
}

impl<'a> Checker<'a> {
    pub fn declare_extern(&mut self, mi: usize, d: &'a ast::FuncDecl, x: &ast::ExternInfo) {
        let subst = Subst::new();
        let (mut params, mut names, mut codes) = (Vec::new(), Vec::new(), String::new());
        let ret = self.resolve_type(&plain(&d.ret), mi, &subst);
        match self.return_code(&d.ret, &ret) {
            Ok(c) => codes.push_str(&c),
            Err(e) => self.err(d.span, format!("result of extern function '{}': {}", d.name, e)),
        }
        for p in &d.params {
            let t = self.resolve_type(&plain(&p.ty), mi, &subst);
            match self.param_code(&p.ty, &t) {
                Ok(c) => codes.push_str(&c),
                Err(e) => self.err(p.span, format!("parameter '{}' of extern function '{}': {}", p.name, d.name, e)),
            }
            params.push(t);
            names.push(p.name.clone());
        }
        if self.modules[mi].funcs.contains_key(&d.name) {
            self.err(d.span, format!("function '{}' is already defined (extern functions cannot be overloaded)", d.name));
        }
        let sig = FuncSig { name: d.name.clone(), params, param_names: names, ret, throws: vec![] };
        let fid = self.new_func(d.name.clone(), FuncKind::Free, sig, false, None, d.span);
        let desc = format!("{};{};{}", x.libs.join("|"), d.name, codes);
        self.queue.push_back(Job { func: fid, kind: JobKind::Extern(desc), module: mi, class: None, iface: None, subst: Rc::new(subst), is_static: true });
        self.modules[mi].funcs.entry(d.name.clone()).or_default().push(FnRef { decl: d, module: mi, func: Some(fid) });
    }

    /// Code of a type that is stored by value in C memory.
    pub fn c_code(&self, t: &Type) -> Result<String, String> {
        Ok(match t {
            Type::Bool => "b".into(),
            Type::Float(FloatTy::F32) => "f".into(),
            Type::Float(FloatTy::F64) => "d".into(),
            Type::Int(i) => match i {
                IntTy::I8 => "1",
                IntTy::I16 => "2",
                IntTy::I32 => "4",
                IntTy::I64 => "8",
                IntTy::U8 => "u",
                IntTy::U16 => "U",
                IntTy::U32 => "w",
                IntTy::U64 => "W",
            }
            .into(),
            Type::Error => "v".into(),
            Type::Class(c) if self.is_pointer(*c) => format!("p{}.", c),
            Type::Nullable(n) => match &**n {
                Type::Class(c) if self.is_pointer(*c) => format!("P{}.", c),
                _ => return Err(format!("type {} has no C form", self.tname(t))),
            },
            Type::Class(c) => match self.class_kind(*c) {
                Some(ClassKind::Struct) => {
                    let mut s = format!("{{{}.", c);
                    for (f, m) in self.classes[*c as usize].fields.iter().zip(&self.cmeta[*c as usize].fields) {
                        match (m.fixed, &f.ty) {
                            (Some(n), Type::Array(e)) => s.push_str(&format!("[{}.{}]", n, self.c_code(e)?)),
                            _ => s.push_str(&self.c_code(&f.ty)?),
                        }
                    }
                    s.push('}');
                    s
                }
                Some(ClassKind::Enum(_)) => format!("e{}", self.c_code(&self.classes[*c as usize].fields[0].ty)?),
                Some(ClassKind::Opaque) => return Err(format!("the contents of '{}' are unknown; use Pointer[{}]", self.tname(t), self.tname(t))),
                _ => return Err(format!("class {} has no C form; use a struct", self.tname(t))),
            },
            t => return Err(format!("type {} has no C form", self.tname(t))),
        })
    }

    fn is_pointer(&self, c: ClassId) -> bool {
        self.cmeta[c as usize].template == "ffi.Pointer"
    }

    /// C can only give back integers for enums, so values read from C cannot contain them.
    fn readable(&self, code: String) -> Result<String, String> {
        if code.contains('e') {
            return Err("an enum cannot be read back from C; use its integer type and fromValue()".into());
        }
        Ok(code)
    }

    fn return_code(&self, te: &TypeExpr, t: &Type) -> Result<String, String> {
        if let Some((_, c)) = c_name(te) {
            return Ok(c.into());
        }
        match t {
            Type::Void => Ok("v".into()),
            Type::Str => Ok("s".into()),
            Type::Nullable(n) if **n == Type::Str => Ok("S".into()),
            t => self.readable(self.c_code(t)?),
        }
    }

    fn param_code(&self, te: &TypeExpr, t: &Type) -> Result<String, String> {
        if let Some((_, c)) = c_name(te) {
            return Ok(c.into());
        }
        if let (TypeExpr::Ref { mutable: true, inner }, Type::Ref(..)) = (te, t) {
            if let Some((_, c)) = c_name(inner) {
                return Ok(format!("*{}", c));
            }
        }
        match t {
            Type::Ref(false, x) => match &**x {
                Type::Str => Ok("s".into()),
                Type::Nullable(n) if **n == Type::Str => Ok("S".into()),
                Type::Array(e) => Ok(format!("a{}", self.c_code(e)?)),
                x => Ok(format!("&{}", self.c_code(x)?)),
            },
            Type::Ref(true, x) => match &**x {
                Type::Array(e) => Ok(format!("m{}", self.readable(self.c_code(e)?)?)),
                Type::Str => Err("C cannot change a String; pass a *UInt8[] buffer".into()),
                x => Ok(format!("*{}", self.readable(self.c_code(x)?)?)),
            },
            Type::Func(ps, r) => {
                let mut s = format!("({}", if **r == Type::Void { "v".to_string() } else { self.c_code(r)? });
                for p in ps {
                    s.push_str(&match p {
                        Type::Str => "s".to_string(),
                        Type::Nullable(n) if **n == Type::Str => "S".to_string(),
                        p => self.readable(self.c_code(p)?)?,
                    });
                }
                s.push(')');
                Ok(s)
            }
            Type::Nullable(n) if **n == Type::Str => Ok("S".into()),
            Type::Str | Type::Array(_) => Err(format!("pass it as a reference: &{}", self.tname(t))),
            t => self.c_code(t),
        }
    }

    pub fn extern_body(&mut self, desc: &str, params: &[LocalId], ret: &Type, span: Span) -> Vec<HStmt> {
        let mut args = vec![HExpr::new(H::Lit(Lit::Str(desc.into())), Type::Str, span)];
        for &p in params {
            let t = self.local_ty(p);
            let read = HExpr::new(H::Local(p), t.clone(), span);
            args.push(match &t {
                Type::Func(ps, r) => self.callback_adapter(read, ps.clone(), (**r).clone(), span),
                _ => read,
            });
        }
        let call = HExpr::new(H::Builtin(Builtin::Ffi, args), ret.clone(), span);
        let kind = if *ret == Type::Void { StmtKind::Expr(call) } else { StmtKind::Return(Some(call)) };
        vec![HStmt { kind, span }]
    }

    /// `(DTVariable[] args) -> f(args[0].castTo(P0), ...)`: every callback has the same shape
    /// for the runtime (Host::call_closure).
    fn callback_adapter(&mut self, f: HExpr, ps: Vec<Type>, r: Type, span: Span) -> HExpr {
        let fty = f.ty.clone();
        let aty = Type::Array(Box::new(Type::Dyn));
        self.lambda_counter += 1;
        let name = format!("<callback#{}>", self.lambda_counter);
        let sig = FuncSig { name: name.clone(), params: vec![aty.clone()], param_names: vec!["args".into()], ret: Type::Dyn, throws: vec![] };
        let fid = self.new_func(name, FuncKind::Lambda, sig, false, None, span);
        let local = |n: &str, ty: &Type| LocalInfo { name: n.into(), ty: ty.clone(), cell: false, span };
        let mut call_args = Vec::new();
        for (i, p) in ps.iter().enumerate() {
            let at = HExpr::new(H::Builtin(Builtin::ArrAt, vec![HExpr::new(H::Local(0), aty.clone(), span), HExpr::new(H::Lit(Lit::Int(i as i128)), Type::int64(), span)]), Type::Dyn, span);
            call_args.push(HExpr::new(H::Cast(Box::new(at), false), p.clone(), span));
        }
        let call = HExpr::new(H::CallClosure(Box::new(HExpr::new(H::Local(1), fty.clone(), span)), call_args), r.clone(), span);
        let body = if r == Type::Void {
            vec![HStmt { kind: StmtKind::Expr(call), span }, HStmt { kind: StmtKind::Return(Some(HExpr::new(H::Lit(Lit::Null), Type::Dyn, span))), span }]
        } else {
            vec![HStmt { kind: StmtKind::Return(Some(HExpr::new(H::Convert(Box::new(call)), Type::Dyn, span))), span }]
        };
        let g = &mut self.funcs[fid as usize];
        g.params = vec![0];
        g.locals = vec![local("args", &aty), local("f", &fty)];
        g.captures = vec![Capture { inner: 1, by_ref: false, owned: false }];
        g.body = body;
        HExpr::new(H::Lambda(fid, vec![CaptureSrc::Value(f)]), Type::Func(vec![aty], Box::new(Type::Dyn)), span)
    }
}
