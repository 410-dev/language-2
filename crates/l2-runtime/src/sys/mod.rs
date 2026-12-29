//! System services of the standard library (spec 14.5–14.11): encodings, files, processes,
//! networking, time, randomness and cryptography.
//!
//! Every operation is one [`SysOp`] reached through the `Sys` builtin, so all three backends
//! share this implementation. Standard library modules call them as intrinsics
//! (`intr.fsReadBytes(path)`); the compiler type-checks the calls against [`SysOp::sig`].
//!
//! Signature letters: `S` String, `s` String?, `I` Int64, `F` Float64, `B` Boolean,
//! `Y` UInt8[] (bytes), `A` String[], `L` Int64[], `M` Dictionary[String, String],
//! `H` resource handle, `D` DTVariable, `V` void; `(..)` is a multiple return.

mod crypto;
mod encoding;
mod fs;
mod net;
mod proc;
pub mod regex;
pub mod shared;
pub mod thread;
mod time;

use crate::value::*;
use std::borrow::Cow;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard};

pub use encoding::{json_convert, json_kind, json_parse, json_stringify};

macro_rules! sys_ops {
    ($($name:ident = $sig:literal),* $(,)?) => {
        #[allow(non_camel_case_types)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum SysOp { $($name),* }
        impl SysOp {
            pub const ALL: &'static [SysOp] = &[$(SysOp::$name),*];
            pub fn name(self) -> &'static str {
                match self { $(SysOp::$name => stringify!($name)),* }
            }
            /// Parameter letters, `>`, result letters (see the module documentation).
            pub fn sig(self) -> &'static str {
                match self { $(SysOp::$name => $sig),* }
            }
            pub fn by_name(n: &str) -> Option<SysOp> {
                Self::ALL.iter().copied().find(|o| o.name() == n)
            }
            pub fn code(self) -> u16 {
                self as u16
            }
            pub fn from_code(c: u16) -> SysOp {
                Self::ALL[c as usize]
            }
        }
    };
}

sys_ops! {
    // ---------------- text encodings, bytes, JSON
    strEncode = "SS>Y",
    bytesDecode = "YS>S",
    bytesToHex = "YB>S",
    // position of the second bytes in the first, from an index on; -1 = none
    bytesFind = "YYI>I",
    bytesFromHex = "S>Y",
    bytesToBase64 = "YB>S",
    bytesFromBase64 = "S>Y",
    numToBytes = "DS>Y",
    numFromBytes = "YSS>D",
    jsonStringify = "DI>S",
    jsonParse = "S>D",
    compare = "DD>I",
    // a shared mutable slot (state changed through read-only references)
    cellNew = "D>H",
    cellGet = "H>D",
    cellSet = "HD>V",

    // ---------------- regular expressions
    regexNew = "SSB>H",
    regexGroupNames = "H>A",
    regexFind = "HSI>L",
    regexFindAll = "HS>L",
    regexReplace = "HSSI>S",
    regexSplit = "HSI>A",
    regexEscape = "S>S",
    regexCheck = "SB>s",
    strMatches = "SS>B",
    strContainsMatch = "SS>B",
    strReplaceRegex = "SSS>S",
    strSplitRegex = "SS>A",
    strFindAllRegex = "SS>A",

    // ---------------- system
    sysSleep = "I>V",
    sysExit = "IB>V",
    sysEnv = "S>s",
    sysSetEnv = "SS>V",
    sysRemoveEnv = "S>V",
    sysEnvAll = ">M",
    sysInfo = "S>s",
    sysCpuCount = ">I",
    sysPid = ">I",
    sysCwd = ">S",
    sysSetCwd = "S>V",

    // ---------------- processes
    procSpawn = "AsBs>H",
    procWait = "H>(ISS)",
    procIsDone = "H>B",
    procKill = "H>V",
    // a process that runs along: input is sent and output taken without waiting
    procStart = "As>H",
    procSend = "HY>V",
    procTake = "HI>Y",
    procHasOutput = "HI>B",
    procDetach = "H>V",
    procCloseInput = "H>V",
    // this program's own standard streams as bytes
    sysWriteOutput = "Y>V",
    sysTakeInput = ">Y",
    sysInputEnded = ">B",

    // ---------------- files and paths
    fsReadBytes = "S>Y",
    fsReadText = "SS>S",
    fsWriteBytes = "SYB>V",
    fsWriteText = "SSSB>V",
    fsExists = "S>B",
    fsIsFile = "S>B",
    fsIsDir = "S>B",
    fsSize = "S>I",
    fsModified = "S>I",
    fsDelete = "S>V",
    fsDeleteDir = "SB>V",
    fsMakeDir = "SB>V",
    fsList = "S>A",
    fsCopy = "SS>V",
    fsMove = "SS>V",
    fsTempDir = ">S",
    fsHomeDir = ">s",
    pathJoin = "A>S",
    pathParent = "S>s",
    pathFileName = "S>s",
    pathStem = "S>s",
    pathExtension = "S>s",
    pathAbsolute = "S>S",
    pathNormalize = "S>S",
    pathSeparator = ">S",
    fileOpen = "SS>H",
    fileRead = "HI>Y",
    fileReadLine = "H>s",
    fileWrite = "HY>V",
    fileSeek = "HI>V",
    filePosition = "H>I",
    fileLength = "H>I",
    fileFlush = "H>V",
    close = "H>V",
    isOpen = "H>B",

    // ---------------- networking
    tcpConnect = "SII>H",
    tcpListen = "SI>H",
    tcpAccept = "H>H",
    tcpRead = "HI>Y",
    tcpReadLine = "H>s",
    tcpWrite = "HY>V",
    tcpSetTimeout = "HI>V",
    tcpLocalAddress = "H>S",
    tcpPeerAddress = "H>S",
    tcpShutdown = "H>V",
    udpBind = "SI>H",
    udpSend = "HYSI>I",
    udpReceive = "HI>(YSI)",
    udpSetTimeout = "HI>V",
    httpRequest = "SSMYI>(IMY)",

    // ---------------- time
    timeNowMillis = ">I",
    timeMonotonicNanos = ">I",
    timeFields = "II>L",
    timeFromFields = "LI>I",
    timeAddCalendar = "IIIIs>(II)",
    timeFormat = "IISs>S",
    timeParse = "SSs>(Ls)",
    tzLocalName = ">s",
    tzAvailable = ">A",
    tzValid = "S>B",
    tzOffset = "sI>I",
    tzOffsetOf = "sL>(II)",
    tzAbbreviation = "sI>S",
    durationString = "I>S",

    // ---------------- randomness
    rngNew = "IB>H",
    rngInt = "HII>I",
    rngLong = "H>I",
    rngFloat = "H>F",
    rngBytes = "HI>Y",
    rngGaussian = "H>F",
    rngIsSeeded = "H>B",
    secureBytes = "I>Y",

    // ---------------- cryptography
    hashAlgorithms = ">A",
    hashDigest = "SY>Y",
    hashNew = "S>H",
    hashUpdate = "HY>V",
    hashFinish = "H>Y",
    hmac = "SYY>Y",
    pbkdf2 = "SYYII>Y",
    hkdf = "SYYYI>Y",
    constantTimeEquals = "YY>B",
    symAlgorithms = ">A",
    symKeySize = "S>I",
    symEncrypt = "SYYBSIY>Y",
    symDecrypt = "SYYBY>Y",
    rsaGenerate = "IH>(HH)",
    rsaGenerateOs = "I>(HH)",
    rsaPublicOf = "H>H",
    rsaToPem = "H>S",
    rsaFromPem = "S>H",
    rsaIsPrivate = "H>B",
    rsaBits = "H>I",
    rsaEncrypt = "HYH>Y",
    rsaEncryptOs = "HY>Y",
    rsaDecrypt = "HY>Y",
    rsaSign = "HYH>Y",
    rsaSignOs = "HY>Y",
    rsaVerify = "HYY>B",

    // ---------------- threads (spec 14.16); millisecond arguments < 0 wait forever
    threadSpawn = "sD>H",
    threadCurrent = ">H",
    threadCount = ">I",
    threadId = "H>I",
    threadName = "H>S",
    threadJoin = "HI>B",
    threadIsAlive = "H>B",
    promiseNew = ">H",
    // a second handle for the thread computing the result; it does not own the result
    promiseWorker = "H>H",
    // these return whether the value was taken, and a value left for the caller to drop
    promiseComplete = "HD>(BD)",
    promiseFail = "HD>(BD)",
    promiseAwait = "HI>D",
    promiseWait = "HI>B",
    // 0 pending, 1 done, 2 failed
    promiseState = "H>I",
    chanNew = "I>H",
    // whether the value was sent (false: closed), and the value when it was not
    chanSend = "HD>(BD)",
    chanReceive = "HI>(BD)",
    chanClose = "H>V",
    chanIsClosed = "H>B",
    chanLength = "H>I",
    mutexNew = "D>H",
    mutexLock = "H>D",
    mutexUnlock = "HD>V",
    mutexGet = "H>D",
    // whether the value was set (false: locked by this thread), and the old or refused value
    mutexSet = "HD>(BD)",
    atomicNew = "I>H",
    atomicGet = "H>I",
    atomicSet = "HI>V",
    atomicAdd = "HI>I",
    atomicSwap = "HI>I",
    atomicCas = "HII>B",

    // ---------------- shared ownership (spec 14.17)
    sharedNew = "D>H",
    // takes the value out for an edit; puts it back
    sharedTake = "H>D",
    sharedPut = "HD>V",
    // gives up one ownership; the value when it was the last
    sharedRelease = "H>D",
    weakNew = "H>H",
    // a new owner, or null when the value is gone
    weakUpgrade = "H>D",

    // ---------------- C memory (spec 17); layouts are ffi type codes
    ffiRead = "IS>D",
    ffiWrite = "ISD>V",
    ffiSize = "S>I",
    ffiReadString = "I>S",
    ffiReadBytes = "II>Y",
    ffiWriteBytes = "IY>V",
    ffiAlloc = "I>I",
    ffiFree = "I>V",

    // ---------------- fonts: font file bytes; text and size to width, height, RGBA pixels
    fontNew = "YD>H",
    fontRender = "HSF>(IIY)",
    fontMeasure = "HSF>F",
}

// ---------------------------------------------------------------------------------------------
// resource handles

impl SysOp {
    /// The argument that moves into the resource, which then drops it (spec 9.6).
    pub fn owned_arg(self) -> Option<usize> {
        use SysOp::*;
        match self {
            cellNew | mutexNew | sharedNew => Some(0),
            cellSet | promiseComplete | promiseFail | threadSpawn | chanSend | mutexUnlock | mutexSet | sharedPut => Some(1),
            _ => None,
        }
    }
}

/// An operating-system resource shared by the standard library objects that refer to it.
/// Handles are shared between threads (spec 9.9); every operation locks the resource.
pub struct Handle {
    kind: &'static str,
    pub res: ResCell,
}

/// The lock around a handle's resource.
pub struct ResCell(Mutex<Resource>);

impl ResCell {
    pub fn borrow(&self) -> MutexGuard<'_, Resource> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn borrow_mut(&self) -> MutexGuard<'_, Resource> {
        self.borrow()
    }
}

impl std::fmt::Debug for Handle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "<{}>", self.kind)
    }
}

impl Handle {
    pub fn kind(&self) -> &'static str {
        self.kind
    }
}

pub enum Resource {
    Closed,
    File(std::io::BufReader<std::fs::File>),
    Tcp(std::io::BufReader<std::net::TcpStream>),
    Listener(std::net::TcpListener),
    Udp(std::net::UdpSocket),
    Process(Box<proc::ProcState>),
    Rng(Box<crypto::Rng>),
    Hasher(Box<dyn digest::DynDigest>),
    RsaPublic(Box<rsa::RsaPublicKey>),
    RsaPrivate(Box<rsa::RsaPrivateKey>),
    Cell(Value),
    Regex(Box<regex::Compiled>),
    Thread(Arc<thread::ThreadState>),
    Promise(Arc<thread::PromiseState>),
    PromiseWorker(Arc<thread::PromiseState>),
    Channel(Arc<thread::Chan>),
    Mutex(Arc<thread::MutexState>),
    Atomic(Arc<std::sync::atomic::AtomicI64>),
    Shared(Arc<shared::SharedState>),
    Weak(Arc<shared::SharedState>),
    Font(Box<crate::font::FontData>),
}

pub(crate) fn handle(kind: &'static str, r: Resource) -> Value {
    Value::Handle(Arc::new(Handle { kind, res: ResCell(Mutex::new(r)) }))
}

// ---------------------------------------------------------------------------------------------
// argument helpers

pub struct Args<'a>(&'a [Value]);

impl<'a> Args<'a> {
    pub(crate) fn v(&self, i: usize) -> Value {
        self.0.get(i).map(|v| v.deref()).unwrap_or(Value::Null)
    }
    pub(crate) fn str(&self, i: usize) -> String {
        match self.v(i) {
            Value::Str(s) => s.to_string(),
            _ => String::new(),
        }
    }
    fn opt_str(&self, i: usize) -> Option<String> {
        match self.v(i) {
            Value::Str(s) => Some(s.to_string()),
            _ => None,
        }
    }
    pub(crate) fn int(&self, i: usize) -> i64 {
        match self.v(i) {
            Value::Int(_, x) => x as i64,
            Value::Float(_, f) => f as i64,
            _ => 0,
        }
    }
    fn bool(&self, i: usize) -> bool {
        matches!(self.v(i), Value::Bool(true))
    }
    pub(crate) fn bytes<H: Host>(&self, i: usize, h: &mut H) -> Result<Vec<u8>, H::Err> {
        match self.0.get(i).map(|v| v.deref()) {
            Some(Value::Array(a)) => match a.items.bytes() {
                Some(b) => Ok(b.into_owned()),
                None => Err(h.throw(ExcKind::IllegalArgument, "expected an array of UInt8".into())),
            },
            Some(Value::Null) | None => Err(h.throw(ExcKind::NullPointer, "bytes are Null".into())),
            Some(other) => Err(h.throw(ExcKind::ClassCast, format!("expected UInt8[], got {}", other.type_name()))),
        }
    }
    /// Borrows the bytes without copying when possible (calls `f`).
    fn with_bytes<H: Host, R>(&self, i: usize, h: &mut H, f: impl FnOnce(&[u8], &mut H) -> Result<R, H::Err>) -> Result<R, H::Err> {
        let v = self.v(i);
        if let Value::Array(a) = &v {
            if let Some(b) = a.items.bytes() {
                let b: Cow<'_, [u8]> = b;
                return f(&b, h);
            }
        }
        let b = self.bytes(i, h)?;
        f(&b, h)
    }
    fn strs(&self, i: usize) -> Vec<String> {
        match self.v(i) {
            Value::Array(a) => a.items.iter().map(|v| if let Value::Str(s) = v.deref() { s.to_string() } else { String::new() }).collect(),
            _ => Vec::new(),
        }
    }
    fn ints(&self, i: usize) -> Vec<i64> {
        match self.v(i) {
            Value::Array(a) => a.items.iter().map(|v| v.deref().as_int() as i64).collect(),
            _ => Vec::new(),
        }
    }
    fn dict(&self, i: usize) -> Vec<(String, String)> {
        match self.v(i) {
            Value::Dict(d) => d
                .entries
                .iter()
                .map(|(k, v)| {
                    let s = |v: &Value| match v.deref() {
                        Value::Str(s) => s.to_string(),
                        other => format!("{:?}", other),
                    };
                    (s(k), s(v))
                })
                .collect(),
            _ => Vec::new(),
        }
    }
    pub(crate) fn handle<H: Host>(&self, i: usize, h: &mut H) -> Result<Arc<Handle>, H::Err> {
        match self.v(i) {
            Value::Handle(x) => Ok(x),
            Value::Null => Err(h.throw(ExcKind::NullPointer, "resource handle is Null".into())),
            other => Err(h.throw(ExcKind::ClassCast, format!("expected a resource handle, got {}", other.type_name()))),
        }
    }
}

pub(crate) fn tuple(v: Vec<Value>) -> Value {
    Value::Tuple(Rc::new(v))
}

pub(crate) fn opt_str(s: Option<String>) -> Value {
    s.map(Value::str).unwrap_or(Value::Null)
}

pub(crate) fn str_array(v: Vec<String>) -> Value {
    Value::array(v.into_iter().map(Value::str).collect(), false)
}

pub(crate) fn int_array(v: Vec<i64>) -> Value {
    Value::packed(Items::Int(IntTy::I64, v), false)
}

pub(crate) fn str_dict(v: Vec<(String, String)>) -> Value {
    let mut d = DictVal::default();
    for (k, x) in v {
        d.insert(Value::str(k), Value::str(x));
    }
    Value::Dict(Rc::new(d))
}

/// Maps an I/O error to the language's exception classes.
pub(crate) fn io_err<H: Host>(e: std::io::Error, what: &str, h: &mut H) -> H::Err {
    use std::io::ErrorKind as K;
    let kind = match e.kind() {
        K::NotFound => ExcKind::FileNotFound,
        K::TimedOut | K::WouldBlock => ExcKind::Timeout,
        _ => ExcKind::IO,
    };
    h.throw(kind, format!("{}: {}", what, e))
}

pub(crate) fn closed<H: Host>(what: &str, h: &mut H) -> H::Err {
    h.throw(ExcKind::IllegalState, format!("{} is closed", what))
}

// ---------------------------------------------------------------------------------------------
// dispatch

/// Runs system operation `code` (the first argument of the `Sys` builtin).
pub fn call<H: Host>(code: u16, args: &[Value], h: &mut H) -> Result<Value, H::Err> {
    let op = SysOp::from_code(code);
    let a = Args(args);
    use SysOp::*;
    match op {
        strEncode | bytesDecode | bytesToHex | bytesFind | bytesFromHex | bytesToBase64 | bytesFromBase64 | numToBytes | numFromBytes | jsonStringify | jsonParse | compare => encoding::call(op, &a, h),
        sysSleep | sysExit | sysEnv | sysSetEnv | sysRemoveEnv | sysEnvAll | sysInfo | sysCpuCount | sysPid | sysCwd | sysSetCwd | procSpawn | procWait | procIsDone | procKill | procStart | procSend | procTake | procHasOutput | procDetach | procCloseInput | sysWriteOutput | sysTakeInput | sysInputEnded => proc::call(op, &a, h),
        fsReadBytes | fsReadText | fsWriteBytes | fsWriteText | fsExists | fsIsFile | fsIsDir | fsSize | fsModified | fsDelete | fsDeleteDir | fsMakeDir | fsList | fsCopy | fsMove | fsTempDir | fsHomeDir | pathJoin | pathParent
        | pathFileName | pathStem | pathExtension | pathAbsolute | pathNormalize | pathSeparator | fileOpen | fileRead | fileReadLine | fileWrite | fileSeek | filePosition | fileLength | fileFlush => fs::call(op, &a, h),
        close => {
            let x = a.handle(0, h)?;
            let old = std::mem::replace(&mut *x.res.borrow_mut(), Resource::Closed);
            match old {
                Resource::File(mut f) => {
                    use std::io::Write;
                    f.get_mut().flush().map_err(|e| io_err(e, "close", h))?;
                }
                Resource::Tcp(s) => {
                    let _ = s.get_ref().shutdown(std::net::Shutdown::Both);
                }
                Resource::Process(mut p) => p.kill(),
                _ => {}
            }
            Ok(Value::Void)
        }
        isOpen => Ok(Value::Bool(!matches!(*a.handle(0, h)?.res.borrow(), Resource::Closed))),
        cellNew => Ok(handle("Cell", Resource::Cell(a.v(0)))),
        cellGet => match &*a.handle(0, h)?.res.borrow() {
            Resource::Cell(v) => Ok(v.clone()),
            _ => Err(closed("cell", h)),
        },
        cellSet => {
            let x = a.handle(0, h)?;
            *x.res.borrow_mut() = Resource::Cell(a.v(1));
            Ok(Value::Void)
        }
        tcpConnect | tcpListen | tcpAccept | tcpRead | tcpReadLine | tcpWrite | tcpSetTimeout | tcpLocalAddress | tcpPeerAddress | tcpShutdown | udpBind | udpSend | udpReceive | udpSetTimeout | httpRequest => net::call(op, &a, h),
        regexNew | regexGroupNames | regexFind | regexFindAll | regexReplace | regexSplit | regexEscape | regexCheck | strMatches | strContainsMatch | strReplaceRegex | strSplitRegex | strFindAllRegex => regex::call(op, &a, h),
        threadSpawn | threadCurrent | threadCount | threadId | threadName | threadJoin | threadIsAlive | promiseNew | promiseWorker | promiseComplete | promiseFail | promiseAwait | promiseWait | promiseState | chanNew | chanSend
        | chanReceive | chanClose | chanIsClosed | chanLength | mutexNew | mutexLock | mutexUnlock | mutexGet | mutexSet | atomicNew | atomicGet | atomicSet | atomicAdd | atomicSwap | atomicCas => thread::call(op, &a, h),
        timeNowMillis | timeMonotonicNanos | timeFields | timeFromFields | timeAddCalendar | timeFormat | timeParse | durationString | tzLocalName | tzAvailable | tzValid | tzOffset | tzOffsetOf | tzAbbreviation => time::call(op, &a, h),
        sharedNew | sharedTake | sharedPut | sharedRelease | weakNew | weakUpgrade => shared::call(op, &a, h),
        ffiRead | ffiWrite | ffiSize | ffiReadString | ffiReadBytes | ffiWriteBytes | ffiAlloc | ffiFree => crate::ffi::memory(op, &a, h),
        fontNew | fontRender | fontMeasure => crate::font::call(op, &a, h),
        _ => crypto::call(op, &a, h),
    }
}
