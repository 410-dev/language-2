//! Value types: structs (spec 10.9), enums (spec 10.10) and Dictionary keys (spec 4.6).

use super::*;
use crate::ast::ClassKind;
use crate::hir::{Expr as HExpr, ExprKind as H, Stmt as HStmt};
use l2_runtime::Builtin;

type Ctor = (FuncId, Vec<Type>, Vec<String>, Access, Vec<ClassId>);

impl<'a> Checker<'a> {
    pub fn class_kind(&self, c: ClassId) -> Option<&'a ClassKind> {
        self.cmeta[c as usize].decl.map(|d| &d.kind)
    }

    /// Whether values of `t` are copied on assignment although they are objects: `Some(true)`
    /// for enums, `Some(false)` for structs.
    pub fn value_class(&self, t: &Type) -> Option<bool> {
        let t = t.deref();
        let c = match t {
            Type::Class(c) => *c,
            Type::Nullable(n) => match &**n {
                Type::Class(c) => *c,
                _ => return None,
            },
            _ => return None,
        };
        match self.class_kind(c) {
            Some(ClassKind::Enum(_)) => Some(true),
            Some(ClassKind::Struct) => Some(false),
            _ => None,
        }
    }

    /// Consuming a struct copies it unless the expression just made it; enum values never change,
    /// so they are shared.
    pub fn consume_value(&mut self, e: HExpr, is_enum: bool) -> HExpr {
        if is_enum || self.fresh(&e) {
            return e;
        }
        let (ty, span) = (e.ty.deref().clone(), e.span);
        HExpr::new(H::Builtin(Builtin::Clone, vec![e]), ty, span)
    }

    /// Whether the value of `e` is held by nothing else.
    pub fn fresh(&self, e: &HExpr) -> bool {
        if matches!(e.ty, Type::Ref(..)) {
            return false;
        }
        match &e.kind {
            H::New(..) | H::Lit(_) | H::CallClosure(..) | H::BuiltinMut(..) | H::Cast(..) | H::Move(_) | H::Builtin(Builtin::Clone | Builtin::Sys | Builtin::Ffi, _) => true,
            H::Call(f, _) => !matches!(self.sigs[*f as usize].ret, Type::Ref(..)),
            H::CallVirtual(s, _) => !matches!(self.selectors[*s as usize].ret, Type::Ref(..)),
            H::NonNull(x) | H::Unwrap(x) | H::Convert(x) => self.fresh(x),
            H::Seq(_, x) => self.fresh(x),
            _ => false,
        }
    }

    /// The variants of an enum type: names and their static fields.
    pub fn enum_variants(&self, t: &Type) -> Option<Vec<(String, GlobalId)>> {
        let Type::Class(c) = t else { return None };
        let Some(ClassKind::Enum(names)) = self.class_kind(*c) else { return None };
        Some(names.iter().filter_map(|n| self.find_static(*c, n).map(|s| (n.clone(), s.global))).collect())
    }

    // ------------------------------------------------------------------ structs
    pub fn check_struct_field(&mut self, ty: &Type, f: &ast::FieldDecl, cname: &str) {
        let base = match ty {
            Type::Array(e) if f.fixed.is_some() => (**e).clone(),
            t => t.non_null(),
        };
        let ok = match &base {
            Type::Int(_) | Type::Float(_) | Type::Bool | Type::Error => true,
            Type::Class(c) => {
                if self.cmeta[*c as usize].state != 2 && self.class_kind(*c) == Some(&ClassKind::Struct) {
                    self.err(f.span, format!("struct '{}' cannot contain itself", cname));
                    return;
                }
                self.value_class(&base).is_some()
            }
            _ => false,
        };
        if !ok {
            let n = self.tname(ty);
            self.err(f.span, format!("a struct field cannot have type {} (allowed: numbers, Boolean, enums, structs and fixed-length arrays T[n] of these)", n));
        }
    }

    /// A struct's constructor without parameters.
    pub fn struct_zero_ctor(&self, t: &Type) -> Option<(ClassId, FuncId)> {
        let Type::Class(c) = t else { return None };
        if self.class_kind(*c) != Some(&ClassKind::Struct) {
            return None;
        }
        self.cmeta[*c as usize].ctors.iter().find(|k| k.1.is_empty()).map(|k| (*c, k.0))
    }

    fn has_zero(&self, t: &Type) -> bool {
        matches!(t, Type::Int(_) | Type::Float(_) | Type::Bool | Type::Nullable(_)) || self.enum_variants(t).is_some() || self.struct_zero_ctor(t).is_some()
    }

    pub fn struct_zero(&mut self, t: &Type, span: Span) -> HExpr {
        if let Some(v) = self.enum_variants(t).and_then(|v| v.into_iter().next()) {
            return HExpr::new(H::Global(v.1), t.clone(), span);
        }
        match self.struct_zero_ctor(t) {
            Some((c, f)) => HExpr::new(H::New(c, f, vec![]), t.clone(), span),
            None => HExpr::new(H::Lit(Lit::Null), t.clone(), span),
        }
    }

    /// The zero value of a struct field without an initializer.
    pub fn zero_field(&mut self, c: ClassId, idx: u32, span: Span) -> HExpr {
        let ty = self.classes[c as usize].fields[idx as usize].ty.clone();
        match (self.cmeta[c as usize].fields[idx as usize].fixed, &ty) {
            (Some(n), Type::Array(e)) => {
                let d = self.default_value_expr(e, span);
                let len = HExpr::new(H::Lit(Lit::Int(n as i128)), Type::int64(), span);
                let fixed = HExpr::new(H::Lit(Lit::Bool(true)), Type::Bool, span);
                HExpr::new(H::Builtin(Builtin::ArrNew, vec![d, len, fixed]), ty.clone(), span)
            }
            _ => self.default_value_expr(&ty, span),
        }
    }

    /// The constructors of a struct that declares none: one parameter per field in declaration
    /// order, and one without parameters when every field has a zero value or an initializer.
    pub fn struct_ctors(&mut self, id: ClassId, decl: &'a ast::ClassDecl, module: usize, subst: &Rc<Subst>, ctors: &mut Vec<Ctor>) {
        let wrap = self.modules[module].wrap;
        let cname = self.classes[id as usize].name.clone();
        let fields = self.classes[id as usize].fields.clone();
        let inits: Vec<&ast::FieldDecl> = decl.fields.iter().filter(|f| !f.mods.is_static).collect();
        let zero = fields.iter().zip(&inits).all(|(f, d)| d.init.is_some() || if let (Some(_), Type::Array(e)) = (d.fixed, &f.ty) { self.has_zero(e) } else { self.has_zero(&f.ty) });
        let mut kinds = Vec::new();
        if !fields.is_empty() {
            kinds.push(false);
        }
        if zero {
            kinds.push(true);
        }
        for z in kinds {
            let (params, names): (Vec<Type>, Vec<String>) = if z { (vec![], vec![]) } else { fields.iter().map(|f| (f.ty.clone(), f.name.clone())).unzip() };
            let sig = FuncSig { name: cname.clone(), params: params.clone(), param_names: names.clone(), ret: Type::Void, throws: vec![] };
            let fid = self.new_func(format!("{}.<init>", cname), FuncKind::Ctor, sig, wrap, Some(id), decl.span);
            ctors.push((fid, params, names, Access::Public, vec![]));
            self.queue.push_back(Job { func: fid, kind: JobKind::StructCtor(z), module, class: Some(id), iface: None, subst: subst.clone(), is_static: false });
        }
    }

    pub fn struct_ctor_body(&mut self, c: ClassId, zero: bool, params: &[LocalId], span: Span) -> Vec<HStmt> {
        let this = self.this_expr(span).unwrap();
        let decl = self.cmeta[c as usize].decl.unwrap();
        let mut out = Vec::new();
        for (i, f) in decl.fields.iter().filter(|f| !f.mods.is_static).enumerate() {
            let ty = self.classes[c as usize].fields[i].ty.clone();
            let x = match (&f.init, zero) {
                (Some(e), true) => {
                    let x = self.expr(e, Some(&ty));
                    self.coerce(x, &ty, e.span)
                }
                (None, true) => self.zero_field(c, i as u32, span),
                (_, false) => HExpr::new(H::Local(params[i + 1]), ty.clone(), span),
            };
            let x = self.consume(x);
            let x = self.fix_length(c, i as u32, x);
            out.push(HStmt { kind: StmtKind::Assign(Place::Field(Box::new(this.clone()), i as u32), x), span: f.span });
        }
        out
    }

    /// Values stored in a `T[n]` field are checked to have length n.
    pub fn fix_length(&mut self, c: ClassId, idx: u32, v: HExpr) -> HExpr {
        let Some(n) = self.cmeta[c as usize].fields[idx as usize].fixed else { return v };
        let (ty, span) = (v.ty.clone(), v.span);
        let len = HExpr::new(H::Lit(Lit::Int(n as i128)), Type::int64(), span);
        HExpr::new(H::Builtin(Builtin::FixLength, vec![v, len]), ty, span)
    }

    pub fn fix_length_at(&mut self, p: &Place, v: HExpr) -> HExpr {
        if let Place::Field(o, idx) = p {
            if let Type::Class(c) = o.ty.deref() {
                return self.fix_length(*c, *idx, v);
            }
        }
        v
    }

    // ------------------------------------------------------------------ Dictionary keys
    /// Key classes that override `equals` need a matching `hash` (spec 4.6).
    pub fn check_dict_keys(&mut self) {
        for (t, span) in std::mem::take(&mut self.dict_keys) {
            let mut seen = Vec::new();
            if let Some((c, nested)) = self.bad_key(&t, false, &mut seen) {
                let n = self.classes[c as usize].name.clone();
                let msg = if nested {
                    format!("'{}' overrides equals() and cannot be used inside a Dictionary key", n)
                } else {
                    format!("class '{}' overrides equals() and needs 'public function Int64 hash()' to be a Dictionary key", n)
                };
                self.err(span, msg);
            }
        }
    }

    fn bad_key(&self, t: &Type, nested: bool, seen: &mut Vec<ClassId>) -> Option<(ClassId, bool)> {
        match t {
            Type::Class(c) => {
                if seen.contains(c) {
                    return None;
                }
                seen.push(*c);
                let ci = &self.classes[*c as usize];
                if ci.equals_fn.is_some() {
                    return (nested || ci.hash_fn.is_none()).then_some((*c, nested));
                }
                ci.fields.iter().find_map(|f| self.bad_key(&f.ty, true, seen))
            }
            Type::Nullable(t) | Type::Array(t) => self.bad_key(t, nested, seen),
            Type::Union(ts) | Type::Tuple(ts) => ts.iter().find_map(|t| self.bad_key(t, true, seen)),
            _ => None,
        }
    }
}
