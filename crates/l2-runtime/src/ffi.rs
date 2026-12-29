//! Calls of C functions and access to C memory (spec 17).
//!
//! The compiler describes every `extern` function by a string `windows|linux|mac;symbol;codes`,
//! where the codes give the result and parameter types:
//!
//! `v` void, `b` bool, `1 2 4 8` signed and `u U w W` unsigned 8/16/32/64-bit integers,
//! `f` float, `d` double, `l L` long / unsigned long, `z` size_t, `s` string, `S` nullable
//! string, `p<class>.` pointer, `P<class>.` nullable pointer, `e<code>` enum (its integer),
//! `{<class>.<codes>}` struct by value, `[<n>.<code>]` fixed array in a struct, `&<code>` const
//! pointer to a value, `*<code>` pointer to a value written back, `a<code>` const array,
//! `m<code>` array written back, `(<result><params>)` callback.

use crate::sys::{Args, SysOp};
use crate::value::*;
use libffi::low;
use libffi::middle::{Cif, Type};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::{c_char, c_long, c_ulong, c_void, CStr, CString};
use std::rc::Rc;

#[derive(Clone, Debug)]
enum C {
    Void,
    Bool,
    Int(IntTy),
    F32,
    F64,
    Long(bool),
    Size,
    Str(bool),
    Ptr(bool, u32),
    Enum(IntTy),
    Struct(u32, Vec<C>),
    Fixed(usize, Box<C>),
    Ref(bool, Box<C>),
    Arr(bool, Box<C>),
    Callback(Rc<(C, Vec<C>)>),
}

// ---------------------------------------------------------------------------------------------
// type codes

struct Codes<'a>(std::iter::Peekable<std::str::Chars<'a>>);

impl Codes<'_> {
    fn num(&mut self) -> usize {
        let mut n = 0;
        while let Some(c) = self.0.next().filter(|c| *c != '.') {
            n = n * 10 + c.to_digit(10).unwrap_or(0) as usize;
        }
        n
    }
    fn until(&mut self, end: char) -> Vec<C> {
        let mut out = Vec::new();
        while self.0.peek().is_some_and(|c| *c != end) {
            out.extend(self.one());
        }
        self.0.next();
        out
    }
    fn one(&mut self) -> Option<C> {
        let c = self.0.next()?;
        Some(match c {
            'v' => C::Void,
            'b' => C::Bool,
            '1' => C::Int(IntTy::I8),
            '2' => C::Int(IntTy::I16),
            '4' => C::Int(IntTy::I32),
            '8' => C::Int(IntTy::I64),
            'u' => C::Int(IntTy::U8),
            'U' => C::Int(IntTy::U16),
            'w' => C::Int(IntTy::U32),
            'W' => C::Int(IntTy::U64),
            'f' => C::F32,
            'd' => C::F64,
            'l' => C::Long(true),
            'L' => C::Long(false),
            'z' => C::Size,
            's' | 'S' => C::Str(c == 'S'),
            'p' | 'P' => C::Ptr(c == 'P', self.num() as u32),
            'e' => match self.one()? {
                C::Int(t) => C::Enum(t),
                _ => return None,
            },
            '{' => {
                let id = self.num() as u32;
                C::Struct(id, self.until('}'))
            }
            '[' => {
                let n = self.num();
                C::Fixed(n, Box::new(self.until(']').pop()?))
            }
            '&' | '*' => C::Ref(c == '*', Box::new(self.one()?)),
            'a' | 'm' => C::Arr(c == 'm', Box::new(self.one()?)),
            '(' => {
                let mut l = self.until(')');
                let r = l.remove(0);
                C::Callback(Rc::new((r, l)))
            }
            _ => return None,
        })
    }
}

fn parse(s: &str) -> Vec<C> {
    let mut c = Codes(s.chars().peekable());
    std::iter::from_fn(|| c.one()).collect()
}

fn int_code(t: IntTy) -> Type {
    match t {
        IntTy::I8 => Type::i8(),
        IntTy::I16 => Type::i16(),
        IntTy::I32 => Type::i32(),
        IntTy::I64 => Type::i64(),
        IntTy::U8 => Type::u8(),
        IntTy::U16 => Type::u16(),
        IntTy::U32 => Type::u32(),
        IntTy::U64 => Type::u64(),
    }
}

impl C {
    /// The C integer type `long` / `size_t` stand for on this platform.
    fn resolved(&self) -> Option<IntTy> {
        let wide = |bytes: usize, signed: bool| match (bytes, signed) {
            (4, true) => IntTy::I32,
            (4, false) => IntTy::U32,
            (_, true) => IntTy::I64,
            _ => IntTy::U64,
        };
        match self {
            C::Int(t) | C::Enum(t) => Some(*t),
            C::Long(s) => Some(wide(size_of::<c_long>(), *s)),
            C::Size => Some(wide(size_of::<usize>(), false)),
            _ => None,
        }
    }

    fn ffi(&self) -> Type {
        match self {
            C::Void => Type::void(),
            C::Bool => Type::u8(),
            C::F32 => Type::f32(),
            C::F64 => Type::f64(),
            C::Struct(_, fs) => {
                let mut v = Vec::new();
                for f in fs {
                    match f {
                        C::Fixed(n, e) => v.extend((0..*n).map(|_| e.ffi())),
                        f => v.push(f.ffi()),
                    }
                }
                Type::structure(v)
            }
            c => match c.resolved() {
                Some(t) => int_code(t),
                None => Type::pointer(),
            },
        }
    }

    /// Size and alignment in memory.
    fn layout(&self) -> (usize, usize) {
        match self {
            C::Void => (0, 1),
            C::Bool => (1, 1),
            C::F32 => (4, 4),
            C::F64 => (8, align_of::<f64>()),
            C::Fixed(n, e) => {
                let (s, a) = e.layout();
                (s * n, a)
            }
            C::Struct(_, fs) => {
                let (mut off, mut al) = (0usize, 1usize);
                for f in fs {
                    let (s, a) = f.layout();
                    off = off.next_multiple_of(a) + s;
                    al = al.max(a);
                }
                (off.next_multiple_of(al), al)
            }
            c => match c.resolved() {
                Some(t) => match t.bits() / 8 {
                    8 => (8, align_of::<u64>()),
                    b => (b as usize, b as usize),
                },
                None => (size_of::<usize>(), align_of::<usize>()),
            },
        }
    }
}

// ---------------------------------------------------------------------------------------------
// values in C memory

/// Zeroed memory aligned for any C type.
struct Buf(Vec<u128>);

impl Buf {
    fn new(bytes: usize) -> Buf {
        Buf(vec![0; bytes.div_ceil(16).max(1)])
    }
    fn ptr(&mut self) -> *mut u8 {
        self.0.as_mut_ptr() as *mut u8
    }
}

/// Memory that has to live until the C function returns.
#[derive(Default)]
struct Keep {
    bufs: Vec<Buf>,
    strs: Vec<CString>,
    vals: Vec<Value>,
}

fn address(v: &Value) -> usize {
    match v {
        Value::Object(o) => match o.fields.borrow().first() {
            Some(Value::Int(_, a)) => *a as i64 as usize,
            _ => 0,
        },
        _ => 0,
    }
}

unsafe fn put_int(t: IntTy, x: i128, p: *mut u8) {
    match t.bits() {
        8 => p.write_unaligned(x as u8),
        16 => (p as *mut u16).write_unaligned(x as u16),
        32 => (p as *mut u32).write_unaligned(x as u32),
        _ => (p as *mut u64).write_unaligned(x as u64),
    }
}

unsafe fn get_int(t: IntTy, p: *const u8) -> i128 {
    let raw = match t.bits() {
        8 => p.read_unaligned() as i128,
        16 => (p as *const u16).read_unaligned() as i128,
        32 => (p as *const u32).read_unaligned() as i128,
        _ => (p as *const u64).read_unaligned() as i128,
    };
    t.wrap(raw)
}

/// Writes `v` as C type `c` to `p`.
unsafe fn store<H: Host>(c: &C, v: &Value, p: *mut u8, keep: &mut Keep, h: &mut H) -> Result<(), H::Err> {
    let v = &v.deref();
    if v.is_null() && !matches!(c, C::Str(true) | C::Ptr(true, _)) {
        return Err(h.throw(ExcKind::NullPointer, "null passed to a C function".into()));
    }
    match c {
        C::Void => {}
        C::Bool => *p = v.as_bool() as u8,
        C::F32 => (p as *mut f32).write_unaligned(v.as_f64() as f32),
        C::F64 => (p as *mut f64).write_unaligned(v.as_f64()),
        C::Enum(t) => {
            let x = match v {
                Value::Object(o) => o.fields.borrow()[0].as_int(),
                _ => 0,
            };
            put_int(*t, x, p);
        }
        C::Str(_) => {
            let q = match v {
                Value::Str(s) => {
                    let s = CString::new(s.as_bytes()).map_err(|_| h.throw(ExcKind::IllegalArgument, "a string passed to C contains a NUL character".into()))?;
                    let q = s.as_ptr();
                    keep.strs.push(s);
                    q
                }
                _ => std::ptr::null(),
            };
            (p as *mut *const c_char).write_unaligned(q);
        }
        C::Ptr(..) => (p as *mut usize).write_unaligned(address(v)),
        C::Struct(_, fs) => {
            let Value::Object(o) = v else { return Err(h.throw(ExcKind::ClassCast, "expected a struct".into())) };
            let vals = o.fields.borrow().clone();
            let mut off = 0usize;
            for (f, x) in fs.iter().zip(&vals) {
                let (s, a) = f.layout();
                off = off.next_multiple_of(a);
                store(f, x, p.add(off), keep, h)?;
                off += s;
            }
        }
        C::Fixed(_, e) => store_items(e, v, p, keep, h)?,
        C::Ref(..) | C::Arr(..) | C::Callback(_) => return Err(h.throw(ExcKind::UnsupportedOperation, "unsupported C value".into())),
        c => {
            let t = c.resolved().unwrap();
            let x = v.as_int();
            if !t.fits(x) {
                return Err(h.throw(ExcKind::Arithmetic, format!("{} does not fit in the C type ({} bits)", x, t.bits())));
            }
            put_int(t, x, p);
        }
    }
    Ok(())
}

unsafe fn store_items<H: Host>(e: &C, v: &Value, p: *mut u8, keep: &mut Keep, h: &mut H) -> Result<(), H::Err> {
    let Value::Array(a) = v else { return Err(h.throw(ExcKind::ClassCast, "expected an array".into())) };
    let size = e.layout().0;
    match (&a.items, e) {
        (Items::U8(x), C::Int(IntTy::U8)) => std::ptr::copy_nonoverlapping(x.as_ptr(), p, x.len()),
        (Items::Float(_, x), C::F32) => x.iter().enumerate().for_each(|(i, f)| (p as *mut f32).add(i).write_unaligned(*f as f32)),
        (Items::Float(_, x), C::F64) => x.iter().enumerate().for_each(|(i, f)| (p as *mut f64).add(i).write_unaligned(*f)),
        (Items::Int(_, x), C::Int(t)) => x.iter().enumerate().for_each(|(i, n)| put_int(*t, *n as i128, p.add(i * size))),
        (items, _) => {
            for (i, x) in items.iter().enumerate() {
                store(e, &x, p.add(i * size), keep, h)?;
            }
        }
    }
    Ok(())
}

fn object(class: u32, fields: Vec<Value>) -> Value {
    Value::Object(Rc::new(Object { class, fields: RefCell::new(fields), freed: Cell::new(false) }))
}

/// Reads a value of C type `c` from `p`.
unsafe fn load<H: Host>(c: &C, p: *const u8, h: &mut H) -> Result<Value, H::Err> {
    Ok(match c {
        C::Void => Value::Void,
        C::Bool => Value::Bool(*p != 0),
        C::F32 => Value::Float(FloatTy::F32, (p as *const f32).read_unaligned() as f64),
        C::F64 => Value::Float(FloatTy::F64, (p as *const f64).read_unaligned()),
        C::Int(t) => Value::Int(*t, get_int(*t, p)),
        C::Long(true) => Value::i64((p as *const c_long).read_unaligned() as i64),
        C::Long(false) => Value::Int(IntTy::U64, (p as *const c_ulong).read_unaligned() as i128),
        C::Size => Value::Int(IntTy::U64, (p as *const usize).read_unaligned() as i128),
        C::Str(nullable) => {
            let q = (p as *const *const c_char).read_unaligned();
            if q.is_null() {
                if *nullable {
                    return Ok(Value::Null);
                }
                return Err(h.throw(ExcKind::NullPointer, "a C function returned a NULL string".into()));
            }
            Value::str(CStr::from_ptr(q).to_string_lossy().into_owned())
        }
        C::Ptr(nullable, class) => {
            let a = (p as *const usize).read_unaligned();
            if a == 0 {
                if *nullable {
                    return Ok(Value::Null);
                }
                return Err(h.throw(ExcKind::NullPointer, "a C function returned NULL; declare the result as Pointer[T]?".into()));
            }
            object(*class, vec![Value::i64(a as i64)])
        }
        C::Struct(class, fs) => {
            let mut off = 0usize;
            let mut out = Vec::with_capacity(fs.len());
            for f in fs {
                let (s, a) = f.layout();
                off = off.next_multiple_of(a);
                out.push(load(f, p.add(off), h)?);
                off += s;
            }
            object(*class, out)
        }
        C::Fixed(n, e) => Value::Array(Rc::new(ArrayVal { items: load_items(e, p, *n, h)?, fixed: true })),
        C::Enum(_) | C::Ref(..) | C::Arr(..) | C::Callback(_) => return Err(h.throw(ExcKind::UnsupportedOperation, "unsupported C value".into())),
    })
}

unsafe fn load_items<H: Host>(e: &C, p: *const u8, n: usize, h: &mut H) -> Result<Items, H::Err> {
    Ok(match e {
        C::Int(IntTy::U8) => Items::U8(std::slice::from_raw_parts(p, n).to_vec()),
        C::F32 => Items::Float(FloatTy::F32, (0..n).map(|i| (p as *const f32).add(i).read_unaligned() as f64).collect()),
        _ => {
            let size = e.layout().0;
            let mut v = Vec::with_capacity(n);
            for i in 0..n {
                v.push(load(e, p.add(i * size), h)?);
            }
            Items::from_values(v)
        }
    })
}

/// Writes what C left in memory back to the storage a `*T` argument refers to.
fn write_back(r: &RefTarget, v: Value) {
    if let (Value::Object(old), Value::Object(new)) = (r.get().deref(), &v) {
        // keep the struct's identity: other references may point into it
        if old.class == new.class {
            let fields = std::mem::take(&mut *new.fields.borrow_mut());
            *old.fields.borrow_mut() = fields;
            return;
        }
    }
    r.set(v);
}

// ---------------------------------------------------------------------------------------------
// libraries

#[cfg(unix)]
mod dl {
    use std::ffi::{c_char, c_int, c_void};
    extern "C" {
        fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(lib: *mut c_void, name: *const c_char) -> *mut c_void;
    }
    /// `None` opens the running process itself.
    pub fn open(name: Option<&str>) -> Option<usize> {
        let c = name.map(|n| std::ffi::CString::new(n).unwrap_or_default());
        let p = unsafe { dlopen(c.as_ref().map(|c| c.as_ptr()).unwrap_or(std::ptr::null()), 2) };
        (!p.is_null()).then_some(p as usize)
    }
    pub fn symbol(lib: usize, name: &str) -> Option<usize> {
        let c = std::ffi::CString::new(name).ok()?;
        let p = unsafe { dlsym(lib as *mut c_void, c.as_ptr()) };
        (!p.is_null()).then_some(p as usize)
    }
}

#[cfg(windows)]
mod dl {
    use std::ffi::{c_char, c_void};
    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryA(name: *const c_char) -> *mut c_void;
        fn GetProcAddress(lib: *mut c_void, name: *const c_char) -> *mut c_void;
    }
    pub fn open(name: Option<&str>) -> Option<usize> {
        let c = std::ffi::CString::new(name.unwrap_or("ucrtbase.dll")).ok()?;
        let p = unsafe { LoadLibraryA(c.as_ptr()) };
        (!p.is_null()).then_some(p as usize)
    }
    pub fn symbol(lib: usize, name: &str) -> Option<usize> {
        let c = std::ffi::CString::new(name).ok()?;
        let p = unsafe { GetProcAddress(lib as *mut c_void, c.as_ptr()) };
        (!p.is_null()).then_some(p as usize)
    }
}

/// File names tried for library `name`: next to the program first, then the system's paths.
fn candidates(name: &str) -> Vec<String> {
    if name.contains(['/', '\\']) {
        return vec![name.to_string()];
    }
    let mut files = Vec::new();
    if cfg!(windows) {
        files.push(if name.ends_with(".dll") { name.to_string() } else { format!("{}.dll", name) });
    } else if cfg!(target_os = "macos") {
        files.push(if name.ends_with(".dylib") { name.to_string() } else { format!("lib{}.dylib", name) });
        files.push(format!("/opt/homebrew/lib/lib{}.dylib", name));
        files.push(format!("/usr/local/lib/lib{}.dylib", name));
        files.push(format!("{0}.framework/{0}", name));
    } else if name.contains(".so") {
        files.push(name.to_string());
    } else {
        files.push(format!("lib{}.so", name));
        // without development packages only the versioned file exists
        files.extend((0..10).map(|v| format!("lib{}.so.{}", name, v)));
    }
    let dir = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf()));
    let mut out: Vec<String> = dir.iter().flat_map(|d| files.iter().filter(|f| !f.starts_with('/')).map(|f| d.join(f).to_string_lossy().into_owned())).filter(|p| std::path::Path::new(p).is_file()).collect();
    out.extend(files);
    out
}

/// A resolved `extern` function.
struct Function {
    code: usize,
    ret: C,
    params: Vec<C>,
    cif: Cif,
}

thread_local! {
    static LIBS: RefCell<HashMap<String, usize>> = RefCell::new(HashMap::new());
    static FUNCS: RefCell<HashMap<String, Rc<Function>>> = RefCell::new(HashMap::new());
}

fn function<H: Host>(desc: &str, h: &mut H) -> Result<Rc<Function>, H::Err> {
    if let Some(f) = FUNCS.with(|f| f.borrow().get(desc).cloned()) {
        return Ok(f);
    }
    let mut parts = desc.splitn(3, ';');
    let (libs, symbol, codes) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""), parts.next().unwrap_or("v"));
    let which = if cfg!(windows) { 0 } else if cfg!(target_os = "macos") { 2 } else { 1 };
    let name = libs.split('|').nth(which).unwrap_or("");
    let lib = match LIBS.with(|l| l.borrow().get(name).copied()) {
        Some(l) => l,
        None => {
            let l = if name.is_empty() { dl::open(None) } else { candidates(name).iter().find_map(|c| dl::open(Some(c))) };
            let Some(l) = l else { return Err(h.throw(ExcKind::IllegalState, format!("library '{}' was not found (needed by C function '{}')", name, symbol))) };
            LIBS.with(|m| m.borrow_mut().insert(name.to_string(), l));
            l
        }
    };
    let Some(code) = dl::symbol(lib, symbol) else {
        let from = if name.is_empty() { "the C library".to_string() } else { format!("library '{}'", name) };
        return Err(h.throw(ExcKind::IllegalState, format!("C function '{}' was not found in {}", symbol, from)));
    };
    let mut cs = parse(codes);
    let ret = cs.remove(0);
    let cif = Cif::new(cs.iter().map(|c| c.ffi()), ret.ffi());
    let f = Rc::new(Function { code, ret, params: cs, cif });
    FUNCS.with(|m| m.borrow_mut().insert(desc.to_string(), f.clone()));
    Ok(f)
}

// ---------------------------------------------------------------------------------------------
// callbacks

struct CallbackData<'a> {
    call: &'a dyn Fn(&(C, Vec<C>), *const *const c_void, *mut u8, &Value),
    types: Rc<(C, Vec<C>)>,
    closure: Value,
    thread: std::thread::ThreadId,
    _cif: Cif,
}

unsafe extern "C" fn trampoline(_cif: &low::ffi_cif, ret: &mut u64, args: *const *const c_void, data: &CallbackData) {
    let is_void = matches!(data.types.0, C::Void);
    if !is_void {
        *ret = 0;
    }
    // values belong to the calling thread: other threads cannot run the language's functions
    if std::thread::current().id() != data.thread {
        eprintln!("a C library called a callback from another thread; the call was ignored");
        return;
    }
    let mut out = [0u8; 16];
    (data.call)(&data.types, args, out.as_mut_ptr(), &data.closure);
    if is_void {
        return;
    }
    // integers narrower than a register are returned widened
    *ret = match data.types.0.resolved() {
        Some(t) => get_int(t, out.as_ptr()) as u64,
        None => (out.as_ptr() as *const u64).read_unaligned(),
    };
}

struct ClosureMem(*mut low::ffi_closure);

impl Drop for ClosureMem {
    fn drop(&mut self) {
        unsafe { low::closure_free(self.0) }
    }
}

// ---------------------------------------------------------------------------------------------
// calls

/// Calls the C function described by `desc`. `*T` arguments are references.
pub fn call<H: Host>(desc: &str, args: &[Value], h: &mut H) -> Result<Value, H::Err> {
    let f = function(desc, h)?;
    let mut keep = Keep::default();
    let mut slots: Vec<Buf> = Vec::with_capacity(f.params.len());
    let mut outs: Vec<(usize, *const u8, usize)> = Vec::new();
    let mut closures: Vec<(ClosureMem, Box<CallbackData>)> = Vec::new();
    let error: RefCell<Option<H::Err>> = RefCell::new(None);
    let host = RefCell::new(h as *mut H);
    // runs a callback; the first exception is kept and thrown when the C function has returned
    let invoke = |types: &(C, Vec<C>), argv: *const *const c_void, out: *mut u8, closure: &Value| {
        if error.borrow().is_some() {
            return;
        }
        // SAFETY: the host is only used by the C function's own callbacks while it runs
        let h = unsafe { &mut **host.borrow() };
        let r = (|| unsafe {
            let mut vals = Vec::new();
            for (i, c) in types.1.iter().enumerate() {
                vals.push(load(c, *argv.add(i) as *const u8, h)?);
            }
            let v = h.call_closure(closure, Value::Array(Rc::new(ArrayVal { items: Items::Vals(vals), fixed: false })))?;
            store(&types.0, &v, out, &mut Keep::default(), h)
        })();
        if let Err(e) = r {
            *error.borrow_mut() = Some(e);
        }
    };
    for (i, (c, v)) in f.params.iter().zip(args).enumerate() {
        let mut slot = Buf::new(c.layout().0.max(8));
        let p = slot.ptr();
        unsafe {
            match c {
                C::Ref(back, t) => {
                    let mut b = Buf::new(t.layout().0);
                    store(t, v, b.ptr(), &mut keep, h)?;
                    (p as *mut *mut u8).write(b.ptr());
                    if *back {
                        outs.push((i, b.ptr(), 1));
                    }
                    keep.bufs.push(b);
                }
                C::Arr(back, t) => {
                    let val = v.deref();
                    let Value::Array(a) = &val else { return Err(h.throw(ExcKind::NullPointer, "null passed to a C function".into())) };
                    if let (Items::U8(x), C::Int(IntTy::U8), false) = (&a.items, &**t, *back) {
                        (p as *mut *const u8).write(x.as_ptr());
                        keep.vals.push(val);
                    } else {
                        let n = a.items.len();
                        let mut b = Buf::new(t.layout().0 * n);
                        store_items(t, &val, b.ptr(), &mut keep, h)?;
                        (p as *mut *mut u8).write(b.ptr());
                        if *back {
                            outs.push((i, b.ptr(), n));
                        }
                        keep.bufs.push(b);
                    }
                }
                C::Callback(types) => {
                    let cif = Cif::new(types.1.iter().map(|c| c.ffi()), types.0.ffi());
                    let raw = cif.as_raw_ptr();
                    let (mem, code) = low::closure_alloc();
                    let mem = ClosureMem(mem);
                    let data = Box::new(CallbackData { call: &invoke, types: types.clone(), closure: v.deref(), thread: std::thread::current().id(), _cif: cif });
                    if low::prep_closure(mem.0, raw, trampoline, &*data as *const CallbackData, code).is_err() {
                        return Err(h.throw(ExcKind::IllegalState, "cannot create a C callback".into()));
                    }
                    (p as *mut *const c_void).write(code.as_ptr());
                    closures.push((mem, data));
                }
                c => store(c, v, p, &mut keep, h)?,
            }
        }
        slots.push(slot);
    }
    crate::builtins::flush_out();
    let mut argv: Vec<*mut c_void> = slots.iter_mut().map(|s| s.ptr() as *mut c_void).collect();
    let mut ret = Buf::new(f.ret.layout().0.max(16));
    unsafe {
        low::call_return_into(f.cif.as_raw_ptr(), low::CodePtr::from_ptr(f.code as *const c_void), argv.as_mut_ptr(), ret.ptr() as *mut _);
    }
    drop(closures);
    if let Some(e) = error.into_inner() {
        return Err(e);
    }
    for (i, p, n) in outs {
        let Value::Ref(r) = &args[i] else { continue };
        let v = unsafe {
            match &f.params[i] {
                C::Ref(_, t) => load(t, p, h)?,
                C::Arr(_, t) => {
                    let fixed = matches!(r.get().deref(), Value::Array(a) if a.fixed);
                    Value::packed(load_items(t, p, n, h)?, fixed)
                }
                _ => continue,
            }
        };
        write_back(r, v);
    }
    unsafe { load(&f.ret, ret.ptr(), h) }
}

// ---------------------------------------------------------------------------------------------
// memory behind Pointer[T]

extern "C" {
    fn calloc(n: usize, size: usize) -> *mut c_void;
    fn free(p: *mut c_void);
}

pub(crate) fn memory<H: Host>(op: SysOp, a: &Args, h: &mut H) -> Result<Value, H::Err> {
    let ty = |s: String, h: &mut H| match parse(&s).pop() {
        Some(c) => Ok(c),
        None => Err(h.throw(ExcKind::UnsupportedOperation, "the pointer's type has no known C layout".into())),
    };
    let checked = |a: i64, h: &mut H| if a == 0 { Err(h.throw(ExcKind::NullPointer, "access through a NULL pointer".into())) } else { Ok(a as usize as *mut u8) };
    Ok(match op {
        SysOp::ffiRead => {
            let (c, p) = (ty(a.str(1), h)?, checked(a.int(0), h)?);
            unsafe { load(&c, p, h)? }
        }
        SysOp::ffiWrite => {
            let (c, p) = (ty(a.str(1), h)?, checked(a.int(0), h)?);
            unsafe { store(&c, &a.v(2), p, &mut Keep::default(), h)? };
            Value::Void
        }
        SysOp::ffiSize => Value::i64(ty(a.str(0), h)?.layout().0 as i64),
        SysOp::ffiReadString => {
            let p = checked(a.int(0), h)?;
            Value::str(unsafe { CStr::from_ptr(p as *const c_char) }.to_string_lossy().into_owned())
        }
        SysOp::ffiReadBytes => {
            let (p, n) = (checked(a.int(0), h)?, a.int(1));
            if n < 0 {
                return Err(h.throw(ExcKind::IllegalArgument, format!("negative length {}", n)));
            }
            Value::bytes(unsafe { std::slice::from_raw_parts(p, n as usize) }.to_vec())
        }
        SysOp::ffiWriteBytes => {
            let p = checked(a.int(0), h)?;
            let b = a.bytes(1, h)?;
            unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), p, b.len()) };
            Value::Void
        }
        SysOp::ffiAlloc => {
            let n = a.int(0);
            let p = if n < 0 { std::ptr::null_mut() } else { unsafe { calloc(1, (n as usize).max(1)) } };
            if p.is_null() {
                return Err(h.throw(ExcKind::IllegalArgument, format!("cannot allocate {} bytes", n)));
            }
            Value::i64(p as usize as i64)
        }
        _ => {
            unsafe { free(a.int(0) as usize as *mut c_void) };
            Value::Void
        }
    })
}
