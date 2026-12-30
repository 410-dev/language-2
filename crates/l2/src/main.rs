//! Command-line interface of language-2.

use l2::driver;
use l2::hir::{Backend, Program, Target};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn usage() -> ExitCode {
    eprintln!(
        "{name} {ver}

USAGE:
    {name} run [--backend interpreter|bytecode|compiler] <file> [args...]
    {name} build <file> [-o <output>] [--target i386|amd64|arm64]... [-O0|-O1|-O2]
    {name} check <file>
    {name} lint <file or directory>... | --rules
    {name} emit-llvm <file> [--target amd64] [-o <file.ll>]
    {name} disasm <file>
    {name} doctor
    {name} sdk install | list | path
    {name} lsp
    {name} dap

Backends: 'interpreter' (tree-walking, default), 'bytecode' (bytecode VM), 'compiler' (LLVM native).
'lsp' runs the language server (Language Server Protocol over stdin/stdout) for editors.
'dap' runs the debugger (Debug Adapter Protocol over stdin/stdout): breakpoints, steps by line or
bytecode instruction, variables, the operand stack.
The program's '@runtime' directive lists which backends it supports.
This toolchain is SDK {sdk}; programs that use another '@using sdk N' run with the installed
SDK N (see '{name} sdk list').",
        name = l2::LANG_NAME,
        ver = env!("CARGO_PKG_VERSION"),
        sdk = l2::sdk::SDK_VERSION
    );
    ExitCode::from(2)
}

struct Opts {
    backend: String,
    output: Option<PathBuf>,
    targets: Vec<Target>,
    opt_level: u8,
    quiet: bool,
    positional: Vec<String>,
}

fn parse_opts(args: &[String], passthrough: bool) -> Result<Opts, String> {
    let mut o = Opts { backend: "interpreter".into(), output: None, targets: Vec::new(), opt_level: 2, quiet: false, positional: Vec::new() };
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        // everything after the source file belongs to the program
        if passthrough && !o.positional.is_empty() {
            o.positional.push(a.clone());
            i += 1;
            continue;
        }
        match a.as_str() {
            "--backend" | "-b" => {
                i += 1;
                o.backend = args.get(i).cloned().ok_or("--backend needs a value")?;
            }
            "-o" | "--output" => {
                i += 1;
                o.output = Some(PathBuf::from(args.get(i).ok_or("-o needs a value")?));
            }
            "--target" | "-t" => {
                i += 1;
                let t = args.get(i).ok_or("--target needs a value")?;
                o.targets.push(match t.as_str() {
                    "i386" => Target::I386,
                    "amd64" => Target::Amd64,
                    "arm64" => Target::Arm64,
                    other => return Err(format!("unknown target '{}'", other)),
                });
            }
            "-O0" => o.opt_level = 0,
            "-O1" => o.opt_level = 1,
            "-O2" | "-O" => o.opt_level = 2,
            "-q" | "--quiet" => o.quiet = true,
            _ => o.positional.push(a.clone()),
        }
        i += 1;
    }
    Ok(o)
}

fn compile(path: &Path, quiet: bool) -> Result<driver::Compilation, ExitCode> {
    match driver::compile_file(path) {
        Ok(c) => {
            if !quiet {
                for w in &c.warnings {
                    eprintln!("{}", c.sources.render(w));
                }
            }
            Ok(c)
        }
        Err(f) => {
            eprint!("{}", f.render());
            Err(ExitCode::from(1))
        }
    }
}

/// Runs a program on the main thread with a large stack: window systems (macOS, GTK) only work
/// on the main thread, whose own stack is too small for deep recursion in the interpreters.
fn on_main_with_big_stack<F: FnOnce() -> i32>(f: F) -> i32 {
    stacker::grow(1 << 30, || std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or(101))
}

fn with_big_stack<F: FnOnce() -> i32 + Send + 'static>(f: F) -> i32 {
    std::thread::Builder::new().stack_size(1 << 30).spawn(f).unwrap().join().unwrap_or(101)
}

fn exit(code: i32) -> ExitCode {
    ExitCode::from((code & 0xff) as u8)
}

fn backend_allowed(p: &Program, b: Backend) -> bool {
    p.config.runtimes.contains(&b)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first().cloned() else {
        return usage();
    };
    let o = match parse_opts(&args[1..], cmd == "run" || cmd == "debuggee") {
        Ok(o) => o,
        Err(e) => {
            eprintln!("error: {}", e);
            return ExitCode::from(2);
        }
    };
    match cmd.as_str() {
        "doctor" => return doctor(o.quiet),
        "sdk" => return sdk_command(o.positional.first().map(|s| s.as_str())),
        "lint" => return lint(&args[1..]),
        "lsp" => return exit(with_big_stack(l2::lsp::serve)),
        "dap" => return ExitCode::from(l2::debug::adapter::serve() as u8),
        "help" | "--help" | "-h" => {
            usage();
            return ExitCode::SUCCESS;
        }
        "version" | "--version" | "-V" => {
            println!("{} {}", l2::LANG_NAME, env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        _ => {}
    }
    let Some(file) = o.positional.first() else {
        return usage();
    };
    let path = PathBuf::from(file);
    // programs written for another SDK version run with that version's toolchain (spec 2.3)
    if let Some(code) = delegate_sdk(&path, &args) {
        return code;
    }
    let prog_args: Vec<String> = o.positional[1..].to_vec();
    let comp = match compile(&path, o.quiet) {
        Ok(c) => c,
        Err(code) => return code,
    };
    let p = comp.program;
    match cmd.as_str() {
        // a program under the debugger, started by 'dap'
        "debuggee" => {
            let Some(link) = l2::debug::take_link() else {
                eprintln!("error: 'debuggee' is started by '{} dap'", l2::LANG_NAME);
                return ExitCode::from(2);
            };
            if !backend_allowed(&p, Backend::Bytecode) {
                eprintln!("error: the debugger needs the 'bytecode' runtime, which this program does not list in its @runtime directive");
                return ExitCode::from(1);
            }
            std::env::set_var("L2_PROGRAM", std::path::absolute(file).unwrap_or_else(|_| path.clone()));
            let sources = comp.sources;
            exit(on_main_with_big_stack(move || l2::debug::run(&p, &sources, prog_args, link)))
        }
        "check" => ExitCode::SUCCESS,
        "disasm" => {
            let m = l2::bytecode::compile(&p);
            print!("{}", l2::bytecode::disassemble(&p, &m));
            ExitCode::SUCCESS
        }
        "emit-llvm" => {
            let t = o.targets.first().copied().unwrap_or_else(l2::native::host_target);
            let ir = l2::llvm::emit_module(&p, t);
            match o.output {
                Some(out) => {
                    if let Err(e) = std::fs::write(&out, ir) {
                        eprintln!("error: cannot write {}: {}", out.display(), e);
                        return ExitCode::from(1);
                    }
                }
                None => print!("{}", ir),
            }
            ExitCode::SUCCESS
        }
        "build" => {
            if !backend_allowed(&p, Backend::Compiler) {
                eprintln!("error: this program does not list 'compiler' in its @runtime directive");
                return ExitCode::from(1);
            }
            let targets = if o.targets.is_empty() { p.config.targets.clone() } else { o.targets.clone() };
            let stem = o.output.clone().map(|p| p.with_extension("")).unwrap_or_else(|| PathBuf::from(path.file_stem().unwrap()));
            let suffix = targets.len() > 1;
            match l2::native::build(&p, &targets, &stem, o.opt_level, suffix) {
                Ok(results) => {
                    let failed = results.iter().any(|r| r.failed);
                    for r in results {
                        match &r.executable {
                            Some(e) => println!("[{}] {}", r.target.name(), e.display()),
                            None => println!("[{}] {}", r.target.name(), r.object.display()),
                        }
                        if let Some(n) = r.note {
                            eprintln!("  note: {}", n);
                        }
                        if r.shared_runtime.is_some() && !o.quiet {
                            eprintln!(
                                "  note: uses the shared runtime of SDK {}: machines that run it need that SDK installed ('{} sdk install') or {} next to it; @compiler(IncludeDependencies=true) builds a self-contained executable",
                                p.config.sdk,
                                l2::LANG_NAME,
                                r.shared_runtime.as_ref().and_then(|f| f.file_name()).map(|f| f.to_string_lossy().to_string()).unwrap_or_default()
                            );
                        }
                    }
                    ExitCode::from(failed as u8)
                }
                Err(e) => {
                    eprintln!("error: {}", e);
                    ExitCode::from(1)
                }
            }
        }
        "run" => {
            // for System.program(); set before any thread starts
            std::env::set_var("L2_PROGRAM", std::path::absolute(&file).unwrap_or_else(|_| path.clone()));
            let backend = match o.backend.as_str() {
                "interpreter" | "interp" | "i" => Backend::Interpreter,
                "bytecode" | "vm" | "b" => Backend::Bytecode,
                "compiler" | "native" | "c" => Backend::Compiler,
                other => {
                    eprintln!("error: unknown backend '{}'", other);
                    return ExitCode::from(2);
                }
            };
            if !backend_allowed(&p, backend) {
                eprintln!("error: this program does not support the '{}' runtime (see its @runtime directive)", o.backend);
                return ExitCode::from(1);
            }
            match backend {
                Backend::Interpreter => exit(on_main_with_big_stack(move || l2::interp::run(&p, prog_args))),
                Backend::Bytecode => exit(on_main_with_big_stack(move || l2::vm::run(&p, prog_args))),
                Backend::Compiler => run_native(&p, &path, prog_args, o.opt_level, o.targets.first().copied()),
            }
        }
        _ => usage(),
    }
}

fn run_native(p: &Program, path: &Path, args: Vec<String>, opt: u8, target: Option<Target>) -> ExitCode {
    let dir = std::env::temp_dir().join(format!("{}-run-{}", l2::LANG_NAME, std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let stem = dir.join(path.file_stem().unwrap());
    let target = target.unwrap_or_else(l2::native::host_target);
    let results = match l2::native::build(p, &[target], &stem, opt, false) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("error: {}", e);
            return ExitCode::from(1);
        }
    };
    let Some((exe, shared)) = results.into_iter().next().and_then(|r| {
        if let Some(n) = &r.note {
            eprintln!("error: {}", n);
        }
        r.executable.map(|e| (e, r.shared_runtime))
    }) else {
        return ExitCode::from(1);
    };
    // the temporary executable finds the shared runtime next to itself
    if let Some(rt) = shared {
        if let Some(name) = rt.file_name() {
            let _ = std::fs::copy(&rt, dir.join(name));
        }
    }
    let status = std::process::Command::new(&exe).args(&args).status();
    let _ = std::fs::remove_dir_all(&dir);
    match status {
        Ok(s) => exit(s.code().unwrap_or(1)),
        Err(e) => {
            eprintln!("error: cannot run {}: {}", exe.display(), e);
            ExitCode::from(1)
        }
    }
}

/// `lint <file or directory>...`: errors, warnings and lint findings of every source file.
/// Exit code 1 when there are any.
fn lint(args: &[String]) -> ExitCode {
    if args.is_empty() {
        return usage();
    }
    if args[0] == "--rules" {
        for (rule, what) in l2::ide::lint::RULES {
            println!("{:<26}{}", rule, what);
        }
        return ExitCode::SUCCESS;
    }
    let args = args.to_vec();
    exit(with_big_stack(move || {
        let mut found = 0;
        for a in &args {
            let path = std::path::absolute(a).unwrap_or_else(|_| PathBuf::from(a));
            if !path.exists() {
                eprintln!("error: cannot read {}", a);
                return 2;
            }
            let ws = l2::ide::Workspace { roots: vec![if path.is_dir() { path.clone() } else { path.parent().map(|p| p.to_path_buf()).unwrap_or_default() }], ..Default::default() };
            let files = if path.is_dir() { l2::ide::workspace_files(&path, &ws) } else { vec![path] };
            for f in files {
                let Ok(text) = std::fs::read_to_string(&f) else {
                    eprintln!("error: cannot read {}", f.display());
                    return 2;
                };
                let r = l2::ide::analyze(&f, &text, &ws, l2::check::ide::Want::Refs, None);
                for d in &r.diags {
                    let kind = if d.severity == l2::diag::Severity::Error { "error" } else { "warning" };
                    println!("{}:{}:{}: {}: {}", f.display(), d.span.line, d.span.col, kind, d.msg);
                }
                for l in &r.lints {
                    println!("{}:{}:{}: warning: {} [{}]", f.display(), l.line, l.col, l.msg, l.rule);
                }
                found += r.diags.len() + r.lints.len();
            }
        }
        (found > 0) as i32
    }))
}

fn doctor(quiet: bool) -> ExitCode {
    let mut ok = true;
    let say = |s: String| {
        if !quiet {
            println!("{}", s);
        }
    };
    match l2::native::find_toolchain() {
        Ok(tc) => {
            say(format!("llc:     {}", tc.llc.display()));
            say(format!("opt:     {}", tc.opt.map(|p| p.display().to_string()).unwrap_or("(not found; IR is not pre-optimised)".into())));
        }
        Err(e) => {
            say(format!("llc:     missing ({})", e));
            ok = false;
        }
    }
    for t in [Target::Amd64, Target::I386, Target::Arm64] {
        for shared in [false, true] {
            let kind = if shared { "shared" } else { "static" };
            match l2::native::find_runtime(t, shared) {
                Some(p) => say(format!("runtime [{}, {}]: {}", t.name(), kind, p.display())),
                None => {
                    say(format!("runtime [{}, {}]: not built (objects only)", t.name(), kind));
                    if t == l2::native::host_target() {
                        ok = false;
                    }
                }
            }
        }
    }
    say(format!("SDK home: {} (this toolchain: SDK {}, installed: {:?})", l2::sdk::home().display(), l2::sdk::SDK_VERSION, l2::sdk::installed()));
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

/// Runs the command with the toolchain of the SDK version the program asks for, when that is
/// not this toolchain's version. `None` = handle it here.
fn delegate_sdk(path: &Path, args: &[String]) -> Option<ExitCode> {
    let src = std::fs::read_to_string(path).ok()?;
    let v = l2::sdk::requested_version(&src)?;
    if v == l2::sdk::SDK_VERSION || std::env::var_os("L2_SDK_DELEGATED").is_some() {
        return None;
    }
    let Some(tool) = l2::sdk::toolchain(v) else {
        // reported by the checker with the list of installed versions
        return None;
    };
    let status = std::process::Command::new(&tool).args(args).env("L2_SDK_DELEGATED", "1").status();
    Some(match status {
        Ok(s) => exit(s.code().unwrap_or(1)),
        Err(e) => {
            eprintln!("error: cannot run the SDK {} toolchain {}: {}", v, tool.display(), e);
            ExitCode::from(1)
        }
    })
}

fn sdk_command(sub: Option<&str>) -> ExitCode {
    match sub {
        Some("install") => match l2::sdk::install() {
            Ok(done) => {
                println!("installed SDK {}:", l2::sdk::SDK_VERSION);
                for d in done {
                    println!("  {}", d);
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("error: {}", e);
                ExitCode::from(1)
            }
        },
        Some("list") => {
            let inst = l2::sdk::installed();
            println!("this toolchain: SDK {}", l2::sdk::SDK_VERSION);
            if inst.is_empty() {
                println!("installed: none ({})", l2::sdk::home().display());
            }
            for v in inst {
                println!("installed: SDK {} ({})", v, l2::sdk::sdk_dir(v).display());
            }
            ExitCode::SUCCESS
        }
        Some("path") => {
            println!("{}", l2::sdk::home().display());
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("usage: {} sdk install | list | path", l2::LANG_NAME);
            ExitCode::from(2)
        }
    }
}
