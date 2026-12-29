//! `Shared[T]` (spec 14.17): members of the value are read through the `Shared` object, changes
//! go through `edit`.

use super::*;
use crate::hir::{Expr as HExpr, ExprKind as H};
use l2_runtime::Builtin;

/// Classes whose `clone()` or `copyReference()` refers to the same object.
const HANDLES: &[&str] = &["system.Shared", "system.Weak", "system.Thread", "system.Promise", "system.Channel", "system.Mutex", "system.AtomicInt64"];

/// Whether an expression reads (part of) the value of a `Shared`.
pub fn in_shared(e: &HExpr) -> bool {
    match &e.kind {
        H::Builtin(Builtin::SharedGet, _) => true,
        H::Field(o, _) | H::Unwrap(o) | H::Convert(o) | H::NonNull(o) | H::Deref(o) => in_shared(o),
        H::Builtin(Builtin::ArrAt | Builtin::ArrFirst | Builtin::ArrLast | Builtin::DictGet, a) => in_shared(&a[0]),
        _ => false,
    }
}

impl<'a> Checker<'a> {
    /// `T` for the type `Shared[T]`.
    pub fn shared_target(&self, t: &Type) -> Option<Type> {
        match t.deref() {
            Type::Class(c) if self.cmeta[*c as usize].template == "system.Shared" => self.cmeta[*c as usize].targs.first().cloned(),
            _ => None,
        }
    }

    /// The value inside a `Shared` object, borrowed.
    pub fn shared_inner(&self, e: &HExpr) -> Option<HExpr> {
        let t = self.shared_target(&e.ty)?;
        Some(HExpr::new(H::Builtin(Builtin::SharedGet, vec![e.clone()]), t, e.span))
    }

    /// A `Shared` made by an expression (`weak.get()!`) and not stored in a variable is owned by a
    /// hidden variable of the enclosing scope, which gives up its ownership at the scope's end.
    pub fn hold_shared(&mut self, e: HExpr) -> HExpr {
        if self.shared_target(&e.ty.deref().non_null()).is_none() || self.manual() || !self.fresh(&e) {
            return e;
        }
        let (ty, span) = (e.ty.clone(), e.span);
        let tmp = self.temp(ty.clone(), span);
        self.cur().scopes.last_mut().unwrap().owned.push(tmp);
        let set = hir::Stmt { kind: StmtKind::Let(tmp, Some(e)), span };
        HExpr::new(H::Seq(vec![set], Box::new(HExpr::new(H::Local(tmp), ty.clone(), span))), ty, span)
    }

    /// Goes to the value inside a `Shared` when `name` is not a field of the object itself.
    pub fn through_shared(&mut self, e: HExpr, name: &str) -> HExpr {
        let e = self.hold_shared(e);
        match e.ty.deref() {
            Type::Class(c) if self.field_index(*c, name).is_none() => self.shared_inner(&e).unwrap_or(e),
            _ => e,
        }
    }

    /// `x.get()`: the value as a read-only reference.
    pub fn shared_method(&mut self, recv: &HExpr, name: &str, args: &'a [ast::Arg], span: Span) -> Option<HExpr> {
        if name != "get" || !args.is_empty() {
            return None;
        }
        let mut e = self.shared_inner(recv)?;
        e.span = span;
        Some(e)
    }

    /// `x.copyReference()`: another reference to the same object.
    pub fn copy_reference(&mut self, recv: HExpr, args: &'a [ast::Arg], span: Span) -> Option<HExpr> {
        self.bargs(args, &[], 0, "copyReference", span)?;
        let ty = recv.ty.deref().clone();
        let ok = matches!(&ty, Type::Class(c) if HANDLES.contains(&self.cmeta[*c as usize].template.as_str()));
        if !ok && !ty.is_error() {
            let n = self.tname(&ty);
            self.err(span, format!("copyReference() is only available on objects that can be shared (Shared, Weak, Thread, Promise, Channel, Mutex, AtomicInt64), not {}; put the value in a Shared[T]", n));
        }
        Some(HExpr::new(H::Builtin(Builtin::Clone, vec![recv]), ty, span))
    }
}
