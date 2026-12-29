//! Shared ownership within one thread: `Shared[T]` and `Weak[T]` (spec 14.17).
//!
//! Every `Shared` object holds a handle to the same state. Owners are counted explicitly:
//! cloning the handle (`copyReference`, or cloning an object that contains it) adds one and the
//! object's `drop()` removes one, so the value is dropped at the same point on every backend.

use super::{closed, handle, Args, Handle, Resource, SysOp};
use crate::value::*;
use std::sync::{Arc, Mutex, MutexGuard};

struct Inner {
    owners: usize,
    /// `None` while the value is being edited, and once the last owner is gone.
    value: Option<Value>,
}

pub struct SharedState(Mutex<Inner>);

impl SharedState {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn state(h: &Handle) -> Option<Arc<SharedState>> {
    match &*h.res.borrow() {
        Resource::Shared(s) => Some(s.clone()),
        _ => None,
    }
}

/// Counts one more owner when `h` belongs to a `Shared`.
pub fn retain(h: &Handle) {
    if let Some(s) = state(h) {
        s.lock().owners += 1;
    }
}

fn state_of(v: &Value) -> Option<Arc<SharedState>> {
    match v {
        Value::Object(o) => match o.fields.borrow().first() {
            Some(Value::Handle(h)) => state(h),
            _ => None,
        },
        _ => None,
    }
}

/// Whether two `Shared` objects refer to the same value.
pub fn same(a: &Value, b: &Value) -> bool {
    matches!((state_of(a), state_of(b)), (Some(x), Some(y)) if Arc::ptr_eq(&x, &y))
}

fn missing<H: Host>(g: &Inner, h: &mut H) -> H::Err {
    let m = if g.owners == 0 { "the shared value was already released" } else { "the shared value is being edited; it cannot be used until edit() returns" };
    h.throw(ExcKind::IllegalState, m.into())
}

/// The value of a `Shared` object, for reading.
pub fn get<H: Host>(v: &Value, h: &mut H) -> Result<Value, H::Err> {
    if v.is_null() {
        return Err(h.throw(ExcKind::NullPointer, "member access on null".into()));
    }
    let Some(s) = state_of(v) else { return Err(closed("shared value", h)) };
    let g = s.lock();
    match &g.value {
        Some(v) => Ok(v.clone()),
        None => Err(missing(&g, h)),
    }
}

pub(super) fn call<H: Host>(op: SysOp, a: &Args, h: &mut H) -> Result<Value, H::Err> {
    if op == SysOp::sharedNew {
        return Ok(handle("Shared", Resource::Shared(Arc::new(SharedState(Mutex::new(Inner { owners: 1, value: Some(a.v(0)) }))))));
    }
    let x = a.handle(0, h)?;
    let s = match &*x.res.borrow() {
        Resource::Shared(s) | Resource::Weak(s) => s.clone(),
        _ => return Err(closed("shared value", h)),
    };
    let mut g = s.lock();
    Ok(match op {
        SysOp::sharedTake => match g.value.take() {
            Some(v) => v,
            None => return Err(missing(&g, h)),
        },
        SysOp::sharedPut => {
            g.value = Some(a.v(1));
            Value::Void
        }
        SysOp::sharedRelease => {
            g.owners = g.owners.saturating_sub(1);
            match g.owners {
                0 => g.value.take().unwrap_or(Value::Null),
                _ => Value::Null,
            }
        }
        SysOp::weakNew => handle("Weak", Resource::Weak(s.clone())),
        _ => {
            if g.owners == 0 {
                return Ok(Value::Null);
            }
            g.owners += 1;
            handle("Shared", Resource::Shared(s.clone()))
        }
    })
}
