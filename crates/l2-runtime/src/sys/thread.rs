//! Threads, promises, channels, mutexes and atomic integers (spec 9.9, 14.16).
//!
//! Values are not shared between threads: a value crossing to another thread becomes a
//! [`Sendable`], which copies every part the value shares with other storage, so the receiving
//! thread is the only user of the result. Synchronisation objects and resource handles are
//! `Arc`s and are shared instead.

use super::{closed, handle, Args, Handle, Resource, SysOp};
use crate::value::*;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------------------------
// values crossing threads

/// A value owned by no thread in particular, on its way to another thread.
pub struct Sendable(Value);

// SAFETY: `Sendable::new` leaves no `Rc` in the value that is reachable from outside it, so
// the reference counts are only ever touched by the thread that currently holds the value.
// Resource handles inside are `Arc`s whose resources are behind a mutex.
unsafe impl Send for Sendable {}

impl Sendable {
    /// Takes `v` for another thread, copying the parts it shares with other storage.
    /// Fails for references (`&T`, `*T`).
    pub fn new(v: Value) -> Result<Sendable, String> {
        detach(v, &mut Memo::new(), false).map(Sendable)
    }

    /// An independent copy of `v`. Only the thread owning `v` (or holding the lock that guards
    /// it) may call this.
    pub fn copy(v: &Value) -> Result<Sendable, String> {
        Sendable::new(v.clone())
    }

    /// Like `copy`, for a copy that the program owns and drops (a language-level `clone()`).
    fn duplicate(v: &Value) -> Result<Sendable, String> {
        detach(v.clone(), &mut Memo::new(), true).map(Sendable)
    }

    pub fn into_value(self) -> Value {
        self.0
    }
}

fn unique<T: Clone>(r: Rc<T>) -> Rc<T> {
    if Rc::strong_count(&r) == 1 && Rc::weak_count(&r) == 0 {
        r
    } else {
        Rc::new((*r).clone())
    }
}

fn take<T: Clone>(r: Rc<T>) -> T {
    Rc::try_unwrap(r).unwrap_or_else(|r| (*r).clone())
}

/// Objects already copied in this transfer (keeps aliasing and cycles intact); the source is
/// kept alive so that its address cannot be reused during the walk.
type Memo = HashMap<*const Object, (Rc<Object>, Rc<Object>)>;

/// `own`: the result is one more owner of the synchronisation objects in it (see [`retain`]).
fn detach(v: Value, memo: &mut Memo, own: bool) -> Result<Value, String> {
    Ok(match v {
        Value::Str(s) => Value::Str(unique(s)),
        Value::Big(b) => Value::Big(unique(b)),
        Value::Array(a) => {
            let mut a = take(a);
            if let Items::Vals(xs) = &mut a.items {
                for x in xs.iter_mut() {
                    *x = detach(std::mem::replace(x, Value::Void), memo, own)?;
                }
            }
            Value::Array(Rc::new(a))
        }
        Value::Dict(d) => {
            let d = take(d);
            let mut out = DictVal { entries: Vec::with_capacity(d.entries.len()), index: d.index };
            for (k, x) in d.entries {
                out.entries.push((detach(k, memo, own)?, detach(x, memo, own)?));
            }
            Value::Dict(Rc::new(out))
        }
        Value::Tuple(t) => {
            let mut out = Vec::new();
            for x in take(t) {
                out.push(detach(x, memo, own)?);
            }
            Value::Tuple(Rc::new(out))
        }
        Value::Object(o) => {
            let key = Rc::as_ptr(&o);
            if let Some((_, c)) = memo.get(&key) {
                return Ok(Value::Object(c.clone()));
            }
            let copy = Rc::new(Object { class: o.class, fields: RefCell::new(Vec::new()), freed: Cell::new(o.freed.get()) });
            let fields = if Rc::strong_count(&o) == 1 { std::mem::take(&mut *o.fields.borrow_mut()) } else { o.fields.borrow().clone() };
            memo.insert(key, (o, copy.clone()));
            let mut out = Vec::with_capacity(fields.len());
            for f in fields {
                out.push(detach(f, memo, own)?);
            }
            *copy.fields.borrow_mut() = out;
            Value::Object(copy)
        }
        Value::Closure(c) => {
            let (func, caps) = match Rc::try_unwrap(c) {
                Ok(c) => (c.func, c.captures),
                Err(c) => (c.func, c.captures.clone()),
            };
            let mut out = Vec::with_capacity(caps.len());
            for x in caps {
                out.push(detach(x, memo, own)?);
            }
            Value::Closure(Rc::new(Closure { func, captures: out }))
        }
        Value::Ref(_) => return Err("a borrowed value cannot be sent to another thread; capture it with a 'move' lambda".into()),
        Value::Handle(x) => {
            let cell = match &*x.res.borrow() {
                Resource::Cell(c) => Some(c.clone()),
                Resource::Shared(_) | Resource::Weak(_) => return Err("a Shared or Weak value belongs to one thread and cannot be sent to another; use a Mutex".into()),
                _ => None,
            };
            match cell {
                Some(c) => handle(x.kind(), Resource::Cell(detach(c, memo, own)?)),
                None => {
                    if own {
                        retain(&x);
                    }
                    Value::Handle(x)
                }
            }
        }
        other => other,
    })
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// `millis` < 0 waits forever.
fn deadline(millis: i64) -> Option<Instant> {
    (millis >= 0).then(|| Instant::now() + Duration::from_millis(millis as u64))
}

/// Waits on `cv` until `ready` holds or the deadline passes; returns whether it holds.
fn wait_until<'a, T>(cv: &Condvar, mut g: MutexGuard<'a, T>, until: Option<Instant>, ready: impl Fn(&T) -> bool) -> (MutexGuard<'a, T>, bool) {
    loop {
        if ready(&g) {
            return (g, true);
        }
        match until {
            None => g = cv.wait(g).unwrap_or_else(|e| e.into_inner()),
            Some(t) => {
                let now = Instant::now();
                if now >= t {
                    return (g, false);
                }
                g = cv.wait_timeout(g, t - now).unwrap_or_else(|e| e.into_inner()).0;
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// threads

pub struct ThreadState {
    pub id: u64,
    pub name: String,
    done: Mutex<bool>,
    cv: Condvar,
}

impl ThreadState {
    fn new(id: u64, name: String) -> Arc<ThreadState> {
        Arc::new(ThreadState { id, name, done: Mutex::new(false), cv: Condvar::new() })
    }
}

thread_local! {
    static CURRENT: RefCell<Option<Arc<ThreadState>>> = const { RefCell::new(None) };
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);
static LIVE: AtomicI64 = AtomicI64::new(0);
static MAIN: OnceLock<Arc<ThreadState>> = OnceLock::new();
static RUNNING: Mutex<Vec<std::thread::JoinHandle<()>>> = Mutex::new(Vec::new());

/// The thread running the caller (threads not started by the language count as `main`).
pub fn current() -> Arc<ThreadState> {
    CURRENT.with(|c| c.borrow().clone()).unwrap_or_else(|| MAIN.get_or_init(|| ThreadState::new(0, "main".into())).clone())
}

pub fn is_main() -> bool {
    current().id == 0
}

/// Starts `run` on a new thread named `name` (default `Thread-<id>`).
pub fn spawn(name: Option<String>, run: Box<dyn FnOnce() + Send>) -> Result<Arc<ThreadState>, String> {
    let id = NEXT_ID.fetch_add(1, Ordering::SeqCst);
    let st = ThreadState::new(id, name.unwrap_or_else(|| format!("Thread-{}", id)));
    let inner = st.clone();
    // deep recursion in the interpreters needs a large (reserved, not committed) stack
    let stack = if cfg!(target_pointer_width = "64") { 256 << 20 } else { 16 << 20 };
    LIVE.fetch_add(1, Ordering::SeqCst);
    let started = std::thread::Builder::new().name(st.name.clone()).stack_size(stack).spawn(move || {
        struct Finish(Arc<ThreadState>);
        impl Drop for Finish {
            fn drop(&mut self) {
                *lock(&self.0.done) = true;
                self.0.cv.notify_all();
                LIVE.fetch_sub(1, Ordering::SeqCst);
            }
        }
        CURRENT.with(|c| *c.borrow_mut() = Some(inner.clone()));
        let _finish = Finish(inner);
        run();
    });
    match started {
        Ok(j) => {
            lock(&RUNNING).push(j);
            Ok(st)
        }
        Err(e) => {
            LIVE.fetch_sub(1, Ordering::SeqCst);
            Err(format!("cannot start a thread: {}", e))
        }
    }
}

/// Waits until every started thread has finished (the end of `main`, spec 14.16).
pub fn join_all() {
    loop {
        let running = std::mem::take(&mut *lock(&RUNNING));
        if running.is_empty() {
            return;
        }
        for j in running {
            let _ = j.join();
        }
    }
}

pub fn thread_handle(st: Arc<ThreadState>) -> Value {
    handle("Thread", Resource::Thread(st))
}

// ---------------------------------------------------------------------------------------------
// promises, channels, mutexes

enum Outcome {
    Pending,
    Done(Sendable),
    Failed(Sendable),
}

pub struct PromiseState {
    owners: AtomicI64,
    state: Mutex<Outcome>,
    cv: Condvar,
}

struct ChanQueue {
    items: VecDeque<Sendable>,
    closed: bool,
}

pub struct Chan {
    owners: AtomicI64,
    q: Mutex<ChanQueue>,
    capacity: usize,
    readable: Condvar,
    writable: Condvar,
}

struct Guarded {
    value: Option<Sendable>,
    owner: Option<u64>,
}

pub struct MutexState {
    owners: AtomicI64,
    m: Mutex<Guarded>,
    cv: Condvar,
}

// The values inside are dropped with the last `Promise`, `Channel` or `Mutex` object that refers
// to them (spec 9.6). Owners are counted explicitly, since the backends keep `Arc`s for
// different lengths of time: `clone()` adds one, dropping the object removes one.

fn owners(r: &Resource) -> Option<&AtomicI64> {
    match r {
        Resource::Promise(p) => Some(&p.owners),
        Resource::Channel(c) => Some(&c.owners),
        Resource::Mutex(m) => Some(&m.owners),
        _ => None,
    }
}

/// Counts one more owner of a promise, channel or mutex.
pub fn retain(h: &Handle) {
    if let Some(n) = owners(&h.res.borrow()) {
        n.fetch_add(1, Ordering::SeqCst);
    }
}

/// Removes one owner of a promise, channel or mutex; after the last one, returns the values
/// it held, for the caller to drop.
pub fn release(h: &Handle) -> Vec<Value> {
    let r = h.res.borrow();
    let last = owners(&r).is_some_and(|n| n.fetch_sub(1, Ordering::SeqCst) == 1);
    if !last {
        return Vec::new();
    }
    let held: Vec<Sendable> = match &*r {
        Resource::Promise(p) => match std::mem::replace(&mut *lock(&p.state), Outcome::Pending) {
            Outcome::Done(v) | Outcome::Failed(v) => vec![v],
            Outcome::Pending => Vec::new(),
        },
        Resource::Channel(c) => std::mem::take(&mut lock(&c.q).items).into(),
        Resource::Mutex(m) => lock(&m.m).value.take().into_iter().collect(),
        _ => Vec::new(),
    };
    held.into_iter().map(Sendable::into_value).collect()
}

/// The result of an operation that takes a value: whether it did, and what the caller drops.
fn taken(ok: bool, back: Option<Sendable>) -> Value {
    super::tuple(vec![Value::Bool(ok), back.map(Sendable::into_value).unwrap_or(Value::Null)])
}

impl MutexState {
    /// Waits until no thread holds the lock (IllegalState when the caller holds it).
    fn acquire(&self) -> Result<MutexGuard<'_, Guarded>, String> {
        let me = current().id;
        let g = lock(&self.m);
        if g.owner == Some(me) {
            return Err("the mutex is already locked by this thread".into());
        }
        Ok(wait_until(&self.cv, g, None, |g| g.owner.is_none()).0)
    }
}

// ---------------------------------------------------------------------------------------------
// operations

macro_rules! res {
    ($a:expr, $i:expr, $h:expr, $variant:ident, $what:literal) => {{
        let x = $a.handle($i, $h)?;
        let r = match &*x.res.borrow() {
            Resource::$variant(s) => Some(s.clone()),
            _ => None,
        };
        match r {
            Some(s) => s,
            None => return Err(closed($what, $h)),
        }
    }};
}

fn send<H: Host>(v: Value, h: &mut H) -> Result<Sendable, H::Err> {
    Sendable::new(v).map_err(|m| h.throw(ExcKind::IllegalArgument, m))
}

fn copy<H: Host>(v: &Sendable, h: &mut H) -> Result<Value, H::Err> {
    Sendable::duplicate(&v.0).map(Sendable::into_value).map_err(|m| h.throw(ExcKind::IllegalArgument, m))
}

pub(super) fn call<H: Host>(op: SysOp, a: &Args, h: &mut H) -> Result<Value, H::Err> {
    use SysOp::*;
    Ok(match op {
        threadSpawn => h.spawn(a.opt_str(0), a.v(1))?,
        threadCurrent => thread_handle(current()),
        threadCount => Value::i64(LIVE.load(Ordering::SeqCst) + 1),
        threadId => Value::i64(res!(a, 0, h, Thread, "thread").id as i64),
        threadName => Value::str(res!(a, 0, h, Thread, "thread").name.clone()),
        threadJoin => {
            let st = res!(a, 0, h, Thread, "thread");
            if st.id == current().id {
                return Err(h.throw(ExcKind::IllegalState, "a thread cannot join itself".into()));
            }
            let (g, done) = wait_until(&st.cv, lock(&st.done), deadline(a.int(1)), |d| *d);
            drop(g);
            Value::Bool(done)
        }
        threadIsAlive => {
            let st = res!(a, 0, h, Thread, "thread");
            let alive = st.id == 0 || !*lock(&st.done);
            Value::Bool(alive)
        }

        promiseNew => handle("Promise", Resource::Promise(Arc::new(PromiseState { owners: AtomicI64::new(1), state: Mutex::new(Outcome::Pending), cv: Condvar::new() }))),
        promiseWorker => handle("Promise", Resource::PromiseWorker(res!(a, 0, h, Promise, "promise"))),
        promiseComplete | promiseFail => {
            let x = a.handle(0, h)?;
            let p = match &*x.res.borrow() {
                Resource::Promise(p) | Resource::PromiseWorker(p) => p.clone(),
                _ => return Err(closed("promise", h)),
            };
            let v = send(a.v(1), h)?;
            let mut s = lock(&p.state);
            if !matches!(*s, Outcome::Pending) {
                return Ok(taken(false, Some(v)));
            }
            // nobody is left to take the result
            if p.owners.load(Ordering::SeqCst) <= 0 {
                return Ok(taken(true, Some(v)));
            }
            *s = if op == promiseComplete { Outcome::Done(v) } else { Outcome::Failed(v) };
            p.cv.notify_all();
            taken(true, None)
        }
        promiseAwait => {
            let p = res!(a, 0, h, Promise, "promise");
            let (s, done) = wait_until(&p.cv, lock(&p.state), deadline(a.int(1)), |s| !matches!(s, Outcome::Pending));
            if !done {
                drop(s);
                return Err(h.throw(ExcKind::Timeout, format!("the promise did not complete within {} ms", a.int(1))));
            }
            match &*s {
                Outcome::Done(v) => copy(v, h)?,
                Outcome::Failed(e) => {
                    let e = copy(e, h)?;
                    drop(s);
                    return Err(h.throw_value(e));
                }
                Outcome::Pending => unreachable!(),
            }
        }
        promiseWait => {
            let p = res!(a, 0, h, Promise, "promise");
            let (s, done) = wait_until(&p.cv, lock(&p.state), deadline(a.int(1)), |s| !matches!(s, Outcome::Pending));
            drop(s);
            Value::Bool(done)
        }
        promiseState => {
            let p = res!(a, 0, h, Promise, "promise");
            let s = lock(&p.state);
            Value::i64(match &*s {
                Outcome::Pending => 0,
                Outcome::Done(_) => 1,
                Outcome::Failed(_) => 2,
            })
        }

        chanNew => {
            let cap = a.int(0);
            if cap < 0 {
                return Err(h.throw(ExcKind::IllegalArgument, format!("channel capacity must be at least 1, got {}", cap)));
            }
            let q = ChanQueue { items: VecDeque::new(), closed: false };
            handle("Channel", Resource::Channel(Arc::new(Chan { owners: AtomicI64::new(1), q: Mutex::new(q), capacity: cap as usize, readable: Condvar::new(), writable: Condvar::new() })))
        }
        chanSend => {
            let c = res!(a, 0, h, Channel, "channel");
            let v = send(a.v(1), h)?;
            let cap = c.capacity;
            let (mut q, _) = wait_until(&c.writable, lock(&c.q), None, |q| q.closed || cap == 0 || q.items.len() < cap);
            if q.closed {
                return Ok(taken(false, Some(v)));
            }
            q.items.push_back(v);
            c.readable.notify_one();
            taken(true, None)
        }
        chanReceive => {
            let c = res!(a, 0, h, Channel, "channel");
            let (mut q, _) = wait_until(&c.readable, lock(&c.q), deadline(a.int(1)), |q| q.closed || !q.items.is_empty());
            let got = q.items.pop_front();
            drop(q);
            c.writable.notify_one();
            match got {
                Some(v) => super::tuple(vec![Value::Bool(true), v.into_value()]),
                None => super::tuple(vec![Value::Bool(false), Value::Null]),
            }
        }
        chanClose => {
            let c = res!(a, 0, h, Channel, "channel");
            lock(&c.q).closed = true;
            c.readable.notify_all();
            c.writable.notify_all();
            Value::Void
        }
        chanIsClosed => Value::Bool(lock(&res!(a, 0, h, Channel, "channel").q).closed),
        chanLength => Value::i64(lock(&res!(a, 0, h, Channel, "channel").q).items.len() as i64),

        mutexNew => {
            let v = send(a.v(0), h)?;
            handle("Mutex", Resource::Mutex(Arc::new(MutexState { owners: AtomicI64::new(1), m: Mutex::new(Guarded { value: Some(v), owner: None }), cv: Condvar::new() })))
        }
        mutexLock => {
            let m = res!(a, 0, h, Mutex, "mutex");
            let mut g = m.acquire().map_err(|e| h.throw(ExcKind::IllegalState, e))?;
            g.owner = Some(current().id);
            g.value.take().map(Sendable::into_value).unwrap_or(Value::Null)
        }
        mutexUnlock => {
            let m = res!(a, 0, h, Mutex, "mutex");
            let v = send(a.v(1), h)?;
            let mut g = lock(&m.m);
            g.value = Some(v);
            g.owner = None;
            m.cv.notify_one();
            Value::Void
        }
        mutexGet => {
            let m = res!(a, 0, h, Mutex, "mutex");
            let g = m.acquire().map_err(|e| h.throw(ExcKind::IllegalState, e))?;
            match &g.value {
                Some(v) => copy(v, h)?,
                None => Value::Null,
            }
        }
        mutexSet => {
            let m = res!(a, 0, h, Mutex, "mutex");
            let v = send(a.v(1), h)?;
            let Ok(mut g) = m.acquire() else { return Ok(taken(false, Some(v))) };
            taken(true, g.value.replace(v))
        }

        atomicNew => handle("AtomicInt64", Resource::Atomic(Arc::new(AtomicI64::new(a.int(0))))),
        atomicGet => Value::i64(res!(a, 0, h, Atomic, "atomic").load(Ordering::SeqCst)),
        atomicSet => {
            res!(a, 0, h, Atomic, "atomic").store(a.int(1), Ordering::SeqCst);
            Value::Void
        }
        atomicAdd => {
            let d = a.int(1);
            Value::i64(res!(a, 0, h, Atomic, "atomic").fetch_add(d, Ordering::SeqCst).wrapping_add(d))
        }
        atomicSwap => Value::i64(res!(a, 0, h, Atomic, "atomic").swap(a.int(1), Ordering::SeqCst)),
        atomicCas => Value::Bool(res!(a, 0, h, Atomic, "atomic").compare_exchange(a.int(1), a.int(2), Ordering::SeqCst, Ordering::SeqCst).is_ok()),
        _ => unreachable!(),
    })
}
