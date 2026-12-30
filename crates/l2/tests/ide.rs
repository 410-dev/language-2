//! Editor tooling (spec 15.4): diagnostics, hover, go to definition, completion, signature help
//! and document symbols on small programs.

use l2::check::ide::Want;
use l2::ide::{self, SymKind, Workspace};
use std::path::{Path, PathBuf};

const SRC: &str = r#"@using sdk 1
using stdio as stdio
using io.File as File

// A point in the plane.
class Point {
    // horizontal coordinate
    public Float64 x = 0.0
    public Float64 y = 0.0
    private Int64 secret = 0
    public Point(Float64 x, Float64 y) {
        this.x = x
        this.y = y
    }
    // distance from the origin
    public function Float64 length() {
        return x.hypotenuse(y)
    }
    public static function Point origin() {
        return new Point(0.0, 0.0)
    }
}

// doubles n
function Int64 twice(Int64 n) {
    return n * 2
}

function void main() {
    Point p = new Point(3.0, 4.0)
    Int64 count = twice(21)
    String name = "hello"
    Int64[] xs = [1, 2, 3]
    stdio.println(f"{p.length()} {count} {name.length()} {xs.length()}")
    //MARK
}
"#;

fn dir() -> PathBuf {
    let d = std::env::temp_dir().join(format!("l2-ide-test-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn main_path() -> PathBuf {
    dir().join("main.l2")
}

/// 1-based (line, column) of the `nth` occurrence of `needle`, plus `offset` columns.
fn pos(src: &str, needle: &str, nth: usize, offset: u32) -> (u32, u32) {
    let mut from = 0;
    let mut seen = 0;
    while let Some(k) = src[from..].find(needle) {
        let at = from + k;
        if seen == nth {
            let before = &src[..at];
            let line = before.matches('\n').count() as u32 + 1;
            let col = before.rsplit('\n').next().unwrap().chars().count() as u32 + 1;
            return (line, col + offset);
        }
        seen += 1;
        from = at + needle.len();
    }
    panic!("'{}' #{} not found", needle, nth)
}

fn with_line(src: &str, code: &str) -> String {
    src.replace("    //MARK", code)
}

fn analyze(src: &str) -> ide::Analysis {
    ide::analyze(&main_path(), src, &Workspace::default(), Want::Refs, None)
}

fn labels(items: &[ide::CompItem]) -> Vec<&str> {
    items.iter().map(|i| i.label.as_str()).collect()
}

#[test]
fn clean_program_has_no_diagnostics() {
    let a = analyze(SRC);
    assert!(a.diags.is_empty(), "{:?}", a.diags);
}

#[test]
fn syntax_errors_are_recovered() {
    let src = with_line(SRC, "    Int64 broken = 1 2\n    String s = 5\n    p.nothing()");
    let a = analyze(&src);
    let msgs: Vec<String> = a.diags.iter().map(|d| format!("{}:{} {}", d.span.line, d.span.col, d.msg)).collect();
    // the syntax error does not hide the type errors after it
    assert!(msgs.iter().any(|m| m.contains("expected")), "{:?}", msgs);
    assert!(msgs.iter().any(|m| m.contains("String")), "{:?}", msgs);
    assert!(msgs.iter().any(|m| m.contains("nothing")), "{:?}", msgs);
    // lexical errors are reported too
    let a = analyze(&with_line(SRC, "    String bad = \"unterminated\n    Int64 z = \"x\""));
    assert!(a.diags.len() >= 2, "{:?}", a.diags);
}

#[test]
fn hover_describes_names() {
    let a = analyze(SRC);
    let h = |needle: &str, nth: usize, off: u32| {
        let (l, c) = pos(SRC, needle, nth, off);
        ide::hover(&a, l, c).map(|h| h.markdown).unwrap_or_default()
    };
    let p = h("p.length", 0, 0);
    assert!(p.contains("Point p"), "{}", p);
    let m = h("p.length", 0, 3);
    assert!(m.contains("function Float64 Point.length()") && m.contains("distance from the origin"), "{}", m);
    let t = h("twice(21)", 0, 1);
    assert!(t.contains("function Int64 twice(Int64 n)") && t.contains("doubles n"), "{}", t);
    let b = h("name.length", 0, 6);
    assert!(b.contains("Int64 String.length()"), "{}", b);
    let x = h("this.x", 0, 5);
    assert!(x.contains("public Float64 x") && x.contains("horizontal coordinate"), "{}", x);
    let cls = h("Point p", 0, 1);
    assert!(cls.contains("public class Point") || cls.contains("class Point"), "{}", cls);
    assert!(cls.contains("A point in the plane."), "{}", cls);
    let ctor = h("new Point(3.0", 0, 5);
    assert!(ctor.contains("Point(Float64 x, Float64 y)"), "{}", ctor);
    let println = h("println", 0, 1);
    assert!(println.contains("stdio.println"), "{}", println);
    let param = h("n * 2", 0, 0);
    assert!(param.contains("Int64 n") && param.contains("parameter"), "{}", param);
    let decl = h("function Int64 twice", 0, 16);
    assert!(decl.contains("twice(Int64 n)"), "{}", decl);
}

#[test]
fn definitions_lead_to_declarations() {
    let a = analyze(SRC);
    let (l, c) = pos(SRC, "twice(21)", 0, 0);
    let (path, dl, dc, _) = ide::definition(&a, l, c).unwrap();
    assert_eq!(path, main_path());
    assert_eq!((dl, dc), pos(SRC, "twice(Int64", 0, 0));
    let (l, c) = pos(SRC, "p.length", 0, 0);
    let (_, dl, dc, _) = ide::definition(&a, l, c).unwrap();
    assert_eq!((dl, dc), pos(SRC, "p = new", 0, 0));
    // standard library declarations are opened from a read-only copy
    let src = with_line(SRC, "    String t = File.readText(\"x.txt\")");
    let a = analyze(&src);
    let (l, c) = pos(&src, "readText", 0, 0);
    let (path, dl, _, _) = ide::definition(&a, l, c).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(path.ends_with(Path::new("stdlib/io/File.l2")), "{}", path.display());
    assert!(text.lines().nth(dl as usize - 1).unwrap().contains("readText"));
}

fn complete_at(src: &str, needle: &str, off: u32) -> Vec<String> {
    let (l, c) = pos(src, needle, 0, off);
    let c = ide::complete(&main_path(), src, &Workspace::default(), l, c).expect("completion");
    labels(&c.items).iter().map(|s| s.to_string()).collect()
}

#[test]
fn member_completion() {
    let src = with_line(SRC, "    p.");
    let items = complete_at(&src, "    p.", 6);
    for want in ["x", "y", "length", "toString", "equals"] {
        assert!(items.iter().any(|i| i == want), "{} missing from {:?}", want, items);
    }
    assert!(!items.iter().any(|i| i == "secret" || i == "origin" || i.starts_with("__")), "{:?}", items);
    // a partly written name, in the middle of an argument list
    let src = with_line(SRC, "    stdio.println(name.su)");
    let items = complete_at(&src, "name.su", 7);
    assert!(items.iter().any(|i| i == "substring") && items.iter().any(|i| i == "toUpperCase"), "{:?}", items);
    let src = with_line(SRC, "    xs.");
    let items = complete_at(&src, "    xs.", 7);
    assert!(items.iter().any(|i| i == "map") && items.iter().any(|i| i == "add"), "{:?}", items);
    let src = with_line(SRC, "    stdio.");
    assert!(complete_at(&src, "    stdio.", 10).iter().any(|i| i == "println"));
    let src = with_line(SRC, "    Int64 m = Int64.");
    let items = complete_at(&src, "Int64.", 6);
    assert!(items.iter().any(|i| i == "MAX") && items.iter().any(|i| i == "random"), "{:?}", items);
    let src = with_line(SRC, "    Point q = Point.");
    let items = complete_at(&src, "Point.", 6);
    assert!(items.iter().any(|i| i == "origin") && !items.iter().any(|i| i == "length"), "{:?}", items);
    let src = with_line(SRC, "    String t = File.");
    let items = complete_at(&src, "File.", 5);
    assert!(items.iter().any(|i| i == "readText"), "{:?}", items);
    // inside the class: private members and `this.`
    let src = SRC.replace("        return x.hypotenuse(y)", "        Int64 s = this.\n        return x.hypotenuse(y)");
    let items = complete_at(&src, "this.\n", 5);
    assert!(items.iter().any(|i| i == "secret"), "{:?}", items);
}

#[test]
fn scope_completion() {
    let src = with_line(SRC, "    co");
    let items = complete_at(&src, "    co\n", 6);
    for want in ["count", "p", "name", "twice", "Point", "stdio", "Int64", "for"] {
        assert!(items.iter().any(|i| i == want), "{} missing from {:?}", want, items);
    }
    // a type in a declaration
    let src = with_line(SRC, "    Poi");
    let items = complete_at(&src, "    Poi\n", 7);
    assert!(items.iter().any(|i| i == "Point"), "{:?}", items);
    // `new` offers classes
    let src = with_line(SRC, "    Point q = new Po");
    let items = complete_at(&src, "new Po", 6);
    assert!(items.iter().any(|i| i == "Point"), "{:?}", items);
    // modules after `using`
    let src = SRC.replace("using io.File as File", "using io.");
    let items = complete_at(&src, "using io.", 9);
    assert!(items.iter().any(|i| i == "File") && items.iter().any(|i| i == "Directory"), "{:?}", items);
    let src = SRC.replace("using io.File as File", "using da");
    let items = complete_at(&src, "using da", 8);
    assert!(items.iter().any(|i| i == "data"), "{:?}", items);
}

fn sig_at(src: &str, needle: &str, off: u32) -> ide::SignatureHelp {
    let (l, c) = pos(src, needle, 0, off);
    ide::signature_help(&main_path(), src, &Workspace::default(), l, c).expect("signature help")
}

#[test]
fn signature_help() {
    let src = with_line(SRC, "    Int64 k = twice()");
    let h = sig_at(&src, "twice()", 6);
    assert_eq!(h.sigs[0].label, "function Int64 twice(Int64 n)");
    assert_eq!(h.active_param, 0);
    assert!(h.sigs[0].doc.as_deref().unwrap_or("").contains("doubles n") || h.sigs[0].def.is_some());
    // unfinished call, second argument
    let src = with_line(SRC, "    Point q = new Point(1.0, ");
    let h = sig_at(&src, "Point(1.0, ", 11);
    assert!(h.sigs[0].label.contains("Point(Float64 x, Float64 y)"), "{}", h.sigs[0].label);
    assert_eq!(h.active_param, 1);
    let src = with_line(SRC, "    String s = name.substring(1, )");
    let h = sig_at(&src, "substring(1, ", 13);
    assert_eq!(h.sigs.len(), 2);
    assert_eq!(h.active_param, 1);
    assert!(h.sigs[h.active_sig].params.len() == 2, "{:?}", h.sigs[h.active_sig].label);
    let src = with_line(SRC, "    stdio.println(p.length())");
    let h = sig_at(&src, "println(p", 8);
    assert!(h.sigs[0].label.contains("println"), "{}", h.sigs[0].label);
    let h = sig_at(&src, "println(p.length()", 17);
    assert!(h.sigs[0].label.contains("Point.length()"), "{}", h.sigs[0].label);
}

#[test]
fn document_symbols() {
    let syms = ide::document_symbols(SRC);
    let names: Vec<&str> = syms.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Point", "twice", "main"]);
    let point = &syms[0];
    let members: Vec<&str> = point.children.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(members, ["x", "y", "secret", "Point", "length", "origin"]);
    assert_eq!(point.kind, SymKind::Class);
    assert_eq!(point.end.0, pos(SRC, "\n}\n\n// doubles", 0, 0).0);
}

/// `using a.B` where `a` is a file that declares `B` (spec 14.1).
#[test]
fn type_of_a_module() {
    let root = dir().join("moduletype");
    std::fs::create_dir_all(root.join("geo")).unwrap();
    let lib = "@using sdk 1\npublic class Circle {\n    public Circle() {}\n}\npublic interface Sized {\n}\npublic function Int64 area() { return 3 }\n";
    std::fs::write(root.join("geo/round.l2"), lib).unwrap();
    let app = root.join("app.l2");
    let src = "@using sdk 1\nusing geo.round.Circle as C\nfunction void main() {\n    C c = new C()\n}\n";
    std::fs::write(&app, src).unwrap();
    let ws = Workspace { roots: vec![root.clone()], ..Default::default() };
    let a = ide::analyze(&app, src, &ws, Want::Refs, None);
    assert!(a.diags.iter().all(|d| d.severity != l2::diag::Severity::Error), "{:?}", a.diags);
    let (l, c) = pos(src, "Circle", 0, 1);
    let h = ide::hover(&a, l, c).expect("hover of the imported type");
    assert!(h.markdown.contains("class Circle"), "{}", h.markdown);
    // the types of the file are completed, its functions are not
    let src = "@using sdk 1\nusing geo.round.\nfunction void main() {\n}\n";
    let items = ide::complete(&app, src, &ws, 2, 17).unwrap().items;
    let names: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
    assert_eq!(names, ["Circle", "Sized"]);
}

#[test]
fn modules_of_a_package() {
    let root = dir().join("pkgtest");
    let lib = root.join("geo");
    std::fs::create_dir_all(&lib).unwrap();
    std::fs::write(root.join("app.l2"), "@using sdk 1\nusing geo.Shape as Shape\nfunction void main() {\n    Shape s = new Shape()\n}\n").unwrap();
    std::fs::write(lib.join("Shape.l2"), "@using sdk 1\npublic class Shape {\n    public Shape() {}\n    public function Int64 corners() { return Helper.count() }\n}\n").unwrap();
    let helper = "@using sdk 1\npublic class Helper {\n    public static function Int64 count() { return 3 }\n}\n";
    std::fs::write(lib.join("Helper.l2"), helper).unwrap();
    let ws = Workspace { roots: vec![root.clone()], ..Default::default() };
    let shape = std::fs::read_to_string(lib.join("Shape.l2")).unwrap();
    let m = ide::module_context(&lib.join("Shape.l2"), &shape, &ws);
    assert_eq!((m.base.as_deref(), m.module.as_str(), m.package.as_str()), (Some(root.as_path()), "geo.Shape", "geo"));
    // a module of a package sees the other types of its package without `using`
    let a = ide::analyze(&lib.join("Shape.l2"), &shape, &ws, Want::Refs, None);
    assert!(a.diags.is_empty(), "{:?}", a.diags);
    // unsaved changes of other files are used
    let mut ws = ws;
    ws.overlays.insert(lib.join("Helper.l2"), helper.replace("count()", "total()"));
    let a = ide::analyze(&lib.join("Shape.l2"), &shape, &ws, Want::Refs, None);
    assert!(a.diags.iter().any(|d| d.msg.contains("count")), "{:?}", a.diags);
}



fn l2_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().filter_map(|e| e.ok()) {
        let p = e.path();
        if p.is_dir() {
            l2_files(&p, out);
        } else if p.extension().map(|e| e == "l2").unwrap_or(false) {
            out.push(p);
        }
    }
}

/// Every source of the repository is analysed without internal errors; programs that compile
/// have no diagnostics, and hover / definition / completion work everywhere.
#[test]
fn repository_sources() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").canonicalize().unwrap();
    let ws = Workspace { roots: vec![root.clone()], ..Default::default() };
    let mut files = Vec::new();
    for d in ["tests/programs", "tests/errors", "examples", "crates/l2/stdlib"] {
        l2_files(&root.join(d), &mut files);
    }
    files.push(root.join("crates/l2/src/prelude.l2"));
    files.sort();
    // panics inside the analysis are caught (and reported as an internal error); count them
    static PANICS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        PANICS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        default_hook(info);
    }));
    // the files are independent of each other: several threads take the next one in turn
    let next = std::sync::atomic::AtomicUsize::new(0);
    let failures = std::sync::Mutex::new(Vec::new());
    let check = || {
        while let Some(f) = files.get(next.fetch_add(1, std::sync::atomic::Ordering::SeqCst)) {
            let text = std::fs::read_to_string(f).unwrap();
            let a = ide::analyze(f, &text, &ws, Want::Refs, None);
            let errors: Vec<String> = a.diags.iter().filter(|d| d.severity == l2::diag::Severity::Error).map(|d| format!("{}:{} {}", d.span.line, d.span.col, d.msg)).collect();
            if errors.iter().any(|e| e.contains("internal error")) {
                failures.lock().unwrap().push(format!("{}: internal error", f.display()));
            }
            let must_be_clean = !f.starts_with(root.join("tests/errors"));
            if must_be_clean && !errors.is_empty() {
                failures.lock().unwrap().push(format!("{}: {:?}", f.display(), errors));
            }
            for (i, line) in text.lines().enumerate() {
                let chars: Vec<char> = line.chars().collect();
                for c in 0..chars.len() {
                    if chars[c].is_alphanumeric() && (c == 0 || !(chars[c - 1].is_alphanumeric() || chars[c - 1] == '_')) {
                        let _ = ide::hover(&a, i as u32 + 1, c as u32 + 1);
                        let _ = ide::definition(&a, i as u32 + 1, c as u32 + 1);
                    }
                }
                if i % 15 == 1 && !line.trim().is_empty() {
                    // at the end of the line, and inside its second word
                    let col = chars.len() as u32 + 1;
                    let _ = ide::complete(f, &text, &ws, i as u32 + 1, col);
                    let _ = ide::signature_help(f, &text, &ws, i as u32 + 1, col.saturating_sub(1).max(1));
                    let words: Vec<usize> = (0..chars.len()).filter(|&c| chars[c].is_alphabetic() && (c == 0 || !chars[c - 1].is_alphanumeric())).collect();
                    if let Some(&w) = words.get(1) {
                        let _ = ide::complete(f, &text, &ws, i as u32 + 1, w as u32 + 2);
                    }
                }
            }
            let _ = ide::document_symbols(&text);
        }
    };
    let threads = std::thread::available_parallelism().map(|n| n.get().clamp(1, 8)).unwrap_or(1);
    std::thread::scope(|s| {
        for _ in 0..threads {
            std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(s, check).unwrap();
        }
    });
    let failures = failures.into_inner().unwrap();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert_eq!(PANICS.load(std::sync::atomic::Ordering::SeqCst), 0, "the analysis panicked");
}

#[test]
fn inside_format_strings() {
    let src = with_line(SRC, "    stdio.println(f\"total: {p.}\")");
    let items = complete_at(&src, "{p.}", 3);
    assert!(items.iter().any(|i| i == "length"), "{:?}", items);
    let src = with_line(SRC, "    stdio.println(f\"total: {twice()}\")");
    let h = sig_at(&src, "{twice(", 7);
    assert_eq!(h.sigs[0].label, "function Int64 twice(Int64 n)");
    // plain text of a string offers nothing
    let (l, c) = pos(&src, "total", 0, 2);
    assert!(ide::complete(&main_path(), &src, &Workspace::default(), l, c).is_none());
}

#[test]
fn unused_generic_code() {
    let src = SRC.replace(
        "// doubles n",
        "class Box[T] {\n    private T value\n    public Box(T v) {\n        this.value = v\n    }\n    public function T get() {\n        T copy = value\n        return copy\n    }\n}\n\nfunction T firstOf[T](T[] xs) {\n    return xs[0]\n}\n\n// doubles n",
    );
    let a = analyze(&src);
    assert!(a.diags.is_empty(), "{:?}", a.diags);
    let (l, c) = pos(&src, "copy = value", 0, 7);
    let h = ide::hover(&a, l, c).expect("hover in a generic class").markdown;
    assert!(h.contains("value") && h.contains("field of"), "{}", h);
    let (l, c) = pos(&src, "xs[0]", 0, 0);
    assert!(ide::hover(&a, l, c).is_some());
    let src2 = src.replace("        T copy = value\n", "        T copy = value\n        this.\n");
    let items = complete_at(&src2, "this.\n", 5);
    assert!(items.iter().any(|i| i == "value") && items.iter().any(|i| i == "get"), "{:?}", items);
}

#[test]
fn type_positions() {
    // type argument of a declaration
    let src = with_line(SRC, "    Dictionary[String, Poi");
    let items = complete_at(&src, "String, Poi", 11);
    assert!(items.iter().any(|i| i == "Point"), "{:?}", items);
    // parameter type
    let src = SRC.replace("// doubles n", "function void take(Poi\n\n// doubles n");
    let items = complete_at(&src, "take(Poi", 8);
    assert!(items.iter().any(|i| i == "Point") && items.iter().any(|i| i == "Int64"), "{:?}", items);
    // field type in a class body
    let src = SRC.replace("    private Int64 secret = 0\n", "    private Int64 secret = 0\n    public Str\n");
    let items = complete_at(&src, "public Str\n", 10);
    assert!(items.iter().any(|i| i == "String"), "{:?}", items);
    // return type
    let src = SRC.replace("// doubles n", "function Poi\n\n// doubles n");
    let items = complete_at(&src, "function Poi\n", 12);
    assert!(items.iter().any(|i| i == "Point"), "{:?}", items);
}


/// A small project: an entry file and a package module.
fn project(name: &str) -> (PathBuf, Workspace) {
    let root = dir().join(name);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("geo")).unwrap();
    std::fs::write(
        root.join("app.l2"),
        "@using sdk 1\nusing stdio as stdio\nusing geo.Shapes as Shapes\n\nfunction void main() {\n    Circle c = new Circle(2.0)\n    Float64 total = c.area() + c.area()\n    Int64 n = Shapes.count()\n    stdio.println(f\"{total} {n} {c.radius}\")\n}\n",
    )
    .unwrap();
    std::fs::write(
        root.join("geo").join("Shapes.l2"),
        "@using sdk 1\n\n// a circle\npublic class Circle {\n    public Float64 radius = 0.0\n    public Circle(Float64 r) {\n        this.radius = r\n    }\n    public function Float64 area() {\n        return radius * radius * 3.0\n    }\n}\n\npublic class Shapes {\n    public static function Int64 count() {\n        Circle one = new Circle(1.0)\n        Float64 a = one.area()\n        return 1\n    }\n}\n",
    )
    .unwrap();
    // `using geo.Shapes` brings the package's types (Circle) along
    let ws = Workspace { roots: vec![root.clone()], ..Default::default() };
    (root, ws)
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap()
}

#[test]
fn references_across_files() {
    let (root, ws) = project("refs");
    let app = root.join("app.l2");
    let shapes = root.join("geo").join("Shapes.l2");
    let src = read(&app);
    assert!(ide::analyze(&app, &src, &ws, Want::Refs, None).diags.is_empty());
    // a method used in two files, from a use
    let (l, c) = pos(&src, "area()", 0, 1);
    let refs = ide::references(&app, &src, &ws, l, c, true);
    let in_app = refs.iter().filter(|r| r.0 == app).count();
    let in_shapes = refs.iter().filter(|r| r.0 == shapes).count();
    assert_eq!((in_app, in_shapes), (2, 2), "{:?}", refs); // two calls here; declaration and a call there
    let without = ide::references(&app, &src, &ws, l, c, false);
    assert_eq!(without.len(), 3);
    // a class: its declaration, constructor, `new` expressions and type uses
    let (l, c) = pos(&src, "Circle c", 0, 1);
    let refs = ide::references(&app, &src, &ws, l, c, true);
    assert_eq!(refs.iter().filter(|r| r.0 == app).count(), 2, "{:?}", refs);
    assert_eq!(refs.iter().filter(|r| r.0 == shapes).count(), 4, "{:?}", refs);
    // a field
    let (l, c) = pos(&src, "c.radius", 0, 3);
    let refs = ide::references(&app, &src, &ws, l, c, true);
    assert_eq!(refs.len(), 5, "{:?}", refs); // declaration, `this.radius`, `radius * radius`, here
    // a local: this file only
    let (l, c) = pos(&src, "c.area", 0, 0);
    let refs = ide::references(&app, &src, &ws, l, c, true);
    assert_eq!(refs.len(), 4, "{:?}", refs);
    let hs = ide::highlights(&app, &src, &ws, l, c);
    assert_eq!(hs.len(), 4);
    assert_eq!(hs.iter().filter(|h| h.3).count(), 1);
}

#[test]
fn rename_symbols() {
    let (root, ws) = project("rename");
    let app = root.join("app.l2");
    let shapes = root.join("geo").join("Shapes.l2");
    let src = read(&app);
    let apply = |edits: &ide::FileEdits, new: &str| -> Vec<(PathBuf, String)> {
        edits
            .iter()
            .map(|(p, spots)| {
                let mut lines: Vec<Vec<char>> = read(p).split('\n').map(|l| l.chars().collect()).collect();
                let mut spots = spots.clone();
                spots.sort_by(|a, b| b.cmp(a));
                for (l, c, n) in spots {
                    let line = &mut lines[l as usize - 1];
                    line.splice(c as usize - 1..(c + n) as usize - 1, new.chars());
                }
                (p.clone(), lines.iter().map(|l| l.iter().collect::<String>()).collect::<Vec<_>>().join("\n"))
            })
            .collect()
    };
    // a class across two files
    let (l, c) = pos(&src, "Circle c", 0, 1);
    assert_eq!(ide::prepare_rename(&app, &src, &ws, l, c).unwrap().0, "Circle");
    let edits = ide::rename(&app, &src, &ws, l, c, "Ring").unwrap();
    let changed = apply(&edits, "Ring");
    for (p, t) in &changed {
        std::fs::write(p, t).unwrap();
    }
    let new_app = read(&app);
    assert!(new_app.contains("Ring c = new Ring(2.0)"), "{}", new_app);
    let new_shapes = read(&shapes);
    assert!(new_shapes.contains("public class Ring {") && new_shapes.contains("    public Ring(Float64 r) {") && new_shapes.contains("Ring one = new Ring(1.0)"), "{}", new_shapes);
    let a = ide::analyze(&app, &new_app, &ws, Want::Refs, None);
    assert!(a.diags.is_empty(), "{:?}", a.diags);
    // a method
    let (l, c) = pos(&new_app, "area()", 0, 0);
    let edits = ide::rename(&app, &new_app, &ws, l, c, "surface").unwrap();
    for (p, t) in apply(&edits, "surface") {
        std::fs::write(p, t).unwrap();
    }
    assert!(read(&shapes).contains("function Float64 surface()") && read(&shapes).contains("one.surface()"));
    let new_app = read(&app);
    assert!(new_app.contains("c.surface() + c.surface()"));
    assert!(ide::analyze(&app, &new_app, &ws, Want::Refs, None).diags.is_empty());
    // invalid names and symbols that cannot be renamed
    let (l, c) = pos(&new_app, "total =", 0, 0);
    assert!(ide::rename(&app, &new_app, &ws, l, c, "for").is_err());
    assert!(ide::rename(&app, &new_app, &ws, l, c, "2x").is_err());
    assert!(ide::rename(&app, &new_app, &ws, l, c, "sum").is_ok());
    let (l, c) = pos(&new_app, "println", 0, 0);
    assert!(ide::prepare_rename(&app, &new_app, &ws, l, c).is_err());
    // `Shapes` is the class of module geo.Shapes: renaming it would break `using geo.Shapes`
    let (l, c) = pos(&new_app, "Shapes.count", 0, 0);
    assert!(ide::prepare_rename(&app, &new_app, &ws, l, c).is_err());
}

#[test]
fn value_types() {
    let src = "@using sdk 1\nusing system.Shared\n// where to go\npublic enum Way { UP, DOWN }\npublic struct Spot {\n    public Int32 x\n    public Way way\n}\nfunction void main() {\n    Way w = Way.DOWN\n    Spot s = Spot(1, w)\n    Shared[Spot] shared = new Shared[Spot](s)\n    Int32 n = shared.x\n    //MARK\n}\n";
    let clean = src.replace("    //MARK\n", "");
    let a = analyze(&clean);
    assert!(a.diags.is_empty(), "{:?}", a.diags);
    let h = |needle: &str, nth: usize, off: u32| {
        let (l, c) = pos(&clean, needle, nth, off);
        ide::hover(&a, l, c).map(|h| h.markdown).unwrap_or_default()
    };
    let way = h("Way w", 0, 0);
    assert!(way.contains("public enum Way") && way.contains("where to go"), "{}", way);
    assert!(h("Spot s", 0, 0).contains("public struct Spot"), "{}", h("Spot s", 0, 0));
    assert!(h("shared.x", 0, 7).contains("Int32 x"), "{}", h("shared.x", 0, 7));
    let (l, c) = pos(&clean, "Way.DOWN", 0, 4);
    let (_, dl, _, _) = ide::definition(&a, l, c).expect("definition of an enum value");
    assert_eq!(dl, 4);
    let complete = |code: &str| {
        let text = src.replace("//MARK", code);
        let (l, c) = pos(&text, code, 0, code.len() as u32);
        let items = ide::complete(&main_path(), &text, &Workspace::default(), l, c).unwrap().items;
        labels(&items).iter().map(|s| s.to_string()).collect::<Vec<_>>()
    };
    let way = complete("Way.");
    assert!(way.contains(&"UP".to_string()) && way.contains(&"values".to_string()), "{:?}", way);
    let spot = complete("s.");
    assert!(spot.contains(&"way".to_string()), "{:?}", spot);
}

// ---------------------------------------------------------------------- completion by type
const TYPED: &str = r#"@using sdk 1
using stdio as stdio

public enum Mood { HAPPY, SAD }

public class Animal {
    public String name = "x"
    public Int32 legs = 4
    public Animal() {}
    public function String greet() { return this.name.clone() }
    public function Boolean isBig() { return legs > 4 }
    public function void rest() {}
}

public class Dog extends Animal {
    public Dog() {}
}

public abstract class Shape {
    public Shape() {}
}

function Int64 total(Int64 a, Int64 b) { return a + b }
function void say(String text) { stdio.println(text) }
function void change(*Animal a) { a.legs = 3 }
function Mood mood(Mood m) { return m }

function void main() {
    Int64 count = 3
    Int32 small = 2
    Float64 ratio = 0.5
    String title = "t"
    Boolean ready = true
    Animal pet = new Animal()
    Dog rex = new Dog()
    Int64[] xs = [1, 2]
    String? maybe = null
    //MARK
    Int64 later = 1
}
"#;

fn typed(code: &str) -> ide::Completion {
    let at = code.find('|').unwrap();
    let src = TYPED.replace("    //MARK", &format!("    {}", code.replacen('|', "", 1)));
    let line = TYPED.lines().position(|l| l.contains("//MARK")).unwrap() as u32 + 1;
    ide::complete(&main_path(), &src, &Workspace::default(), line, 5 + code[..at].chars().count() as u32).unwrap_or_else(|| panic!("no completion for {}", code))
}

/// The candidates of `code` that fit, best first, and how `label` fits.
fn fit(c: &ide::Completion, label: &str) -> Option<ide::Fit> {
    c.items.iter().find(|i| i.label == label).map(|i| i.fit)
}

#[test]
fn completion_compares_types() {
    use ide::Fit::*;
    let c = typed("Int64 n = |");
    assert_eq!(c.needs.as_deref(), Some("Int64"));
    assert_eq!((fit(&c, "count"), fit(&c, "small"), fit(&c, "ratio"), fit(&c, "title"), fit(&c, "total")), (Some(Exact), Some(Converts), Some(Mismatch), Some(Mismatch), Some(Exact)));
    assert_eq!(c.items[0].label, "count");
    assert_eq!(c.items[0].value, "Int64");
    // what is declared later, or by this very line, is no candidate; neither are other keywords
    for no in ["later", "n", "for", "return", "class"] {
        assert_eq!(fit(&c, no), None, "{}", no);
    }
    // a partly written name, and members
    assert_eq!(typed("Int64 n = co|").items[0].label, "count");
    let c = typed("Boolean b = pet.|");
    assert_eq!((c.items[0].label.as_str(), fit(&c, "greet"), fit(&c, "rest"), fit(&c, "legs")), ("isBig", Some(Mismatch), Some(Mismatch), Some(Mismatch)));
    let c = typed("String s = pet.|");
    assert_eq!(c.items[0].fit, Exact);
    assert!(fit(&c, "name") == Some(Exact) && fit(&c, "greet") == Some(Exact) && fit(&c, "legs") == Some(Mismatch));
    // built-in members too
    let c = typed("Int64 n = title.|");
    assert_eq!((fit(&c, "length"), fit(&c, "trim")), (Some(Exact), Some(Mismatch)));
    let c = typed("Int64 n = xs.|");
    assert_eq!((fit(&c, "first"), fit(&c, "slice"), fit(&c, "sort")), (Some(Exact), Some(Mismatch), Some(Mismatch)));
    // conditions, comparisons and arithmetic
    let c = typed("if (|) { }");
    assert_eq!((c.items[0].label.as_str(), fit(&c, "count"), fit(&c, "true")), ("ready", Some(Mismatch), Some(Exact)));
    let c = typed("Boolean b = small == |");
    assert_eq!((fit(&c, "small"), fit(&c, "count"), fit(&c, "title")), (Some(Exact), Some(Converts), Some(Mismatch)));
    let c = typed("count += |");
    assert_eq!((fit(&c, "count"), fit(&c, "title")), (Some(Exact), Some(Mismatch)));
    // text takes everything but a call without a result
    let c = typed("String s = title + |");
    assert_eq!((fit(&c, "count"), fit(&c, "say")), (Some(Unknown), Some(Mismatch)));
    let c = typed("for (x in |) { }");
    assert_eq!((c.items[0].label.as_str(), fit(&c, "count")), ("xs", Some(Mismatch)));
    // subclasses fit, abstract classes cannot be made
    let c = typed("Animal a = |");
    assert_eq!((fit(&c, "pet"), fit(&c, "rex"), fit(&c, "new Animal"), fit(&c, "title")), (Some(Exact), Some(Converts), Some(Exact), Some(Mismatch)));
    let c = typed("Animal a = new |");
    assert_eq!((c.items[0].label.as_str(), fit(&c, "Dog"), fit(&c, "Shape"), fit(&c, "Mood")), ("Animal", Some(Converts), None, None));
    // nullable
    assert_eq!(fit(&typed("String s = |"), "maybe"), Some(Mismatch));
    let c = typed("String? s = |");
    assert_eq!((fit(&c, "maybe"), fit(&c, "title"), fit(&c, "null")), (Some(Exact), Some(Exact), Some(Converts)));
    // in a branch where it cannot be null
    assert_eq!(fit(&typed("if (maybe != null) { String s = | }"), "maybe"), Some(Exact));
}

#[test]
fn completion_of_arguments() {
    use ide::Fit::*;
    // also while arguments are missing
    for code in ["total(|)", "total(1, |)", "total(count, |", "Int64 k = total(|)"] {
        let c = typed(code);
        assert_eq!((c.items[0].label.as_str(), fit(&c, "title")), ("count", Some(Mismatch)), "{}", code);
    }
    let c = typed("say(|)");
    assert_eq!((c.items[0].label.as_str(), c.needs.as_deref()), ("title", Some("String")));
    // the first of `from` and `(from, to)`
    let c = typed("title.substring(|)");
    assert_eq!((c.items[0].label.as_str(), fit(&c, "title")), ("count", Some(Mismatch)));
    let c = typed("xs.add(|)");
    assert_eq!((c.items[0].label.as_str(), c.needs.as_deref()), ("count", Some("Int64")));
    // a mutable reference is written with `*`
    let c = typed("change(|)");
    let pet = c.items.iter().find(|i| i.label == "pet").unwrap();
    assert_eq!((pet.fit, pet.prefix), (Exact, "*"));
    let c = typed("change(*|)");
    let pet = c.items.iter().find(|i| i.label == "pet").unwrap();
    assert_eq!((pet.fit, pet.prefix), (Exact, ""));
    // the values of an enum
    let c = typed("mood(|)");
    assert_eq!(c.items[0].label, "Mood.HAPPY");
    assert_eq!(c.items.iter().filter(|i| i.label.starts_with("Mood.")).count(), 2);
}

#[test]
fn completion_offers_valid_names() {
    // moved away: reading it would be an error
    let src = TYPED.replace("    //MARK", "    Animal other = pet\n    Animal third = ");
    let (l, _) = pos(&src, "Animal third", 0, 0);
    let d = ide::complete(&main_path(), &src, &Workspace::default(), l, 20).unwrap();
    assert!(d.items.iter().any(|i| i.label == "other") && !d.items.iter().any(|i| i.label == "pet"), "{:?}", labels(&d.items));
    // statements begin with other words than values
    let c = typed("|");
    let l = labels(&c.items);
    assert!(l.contains(&"return") && l.contains(&"for") && !l.contains(&"class") && !l.contains(&"extends") && !l.contains(&"and"), "{:?}", l);
    // members of a class, and the top of a file
    let src = TYPED.replace("    public Dog() {}", "    pu");
    let (l, col) = pos(&src, "    pu\n", 0, 6);
    let d = ide::complete(&main_path(), &src, &Workspace::default(), l, col).unwrap();
    assert!(d.items.iter().any(|i| i.label == "public") && !d.items.iter().any(|i| i.label == "return" || i.label == "count"), "{:?}", labels(&d.items));
    let src = TYPED.replace("function Int64 total", "fu\nfunction Int64 total");
    let (l, col) = pos(&src, "fu\n", 0, 2);
    let d = ide::complete(&main_path(), &src, &Workspace::default(), l, col).unwrap();
    assert!(d.items.iter().any(|i| i.label == "function") && !d.items.iter().any(|i| i.label == "return"), "{:?}", labels(&d.items));
    // only exceptions can be caught
    let c = typed("try { say(\"a\") } catch (|) { }");
    let l = labels(&c.items);
    assert!(l.contains(&"RuntimeException") && !l.contains(&"Animal") && !l.contains(&"Int64"), "{:?}", l);
    // nothing in a number
    let src = TYPED.replace("    //MARK", "    Int64 n = 12");
    let (l, col) = pos(&src, "n = 12", 0, 6);
    assert!(ide::complete(&main_path(), &src, &Workspace::default(), l, col).is_none());
}

// ---------------------------------------------------------------------- lint
fn lints(src: &str) -> Vec<(String, u32)> {
    let a = analyze(src);
    assert!(a.diags.iter().all(|d| d.severity != l2::diag::Severity::Error), "{:?}", a.diags);
    a.lints.iter().map(|l| (l.rule.to_string(), l.line)).collect()
}

#[test]
fn lint_rules() {
    let src = r#"@using sdk 1
using stdio as stdio
using io.File as File
using io.Path as Path

public class Lamp implements Droppable {
    private Int64 used = 1
    private Int64 idle = 2
    public Lamp() {}
    @Override
    public function void drop() { stdio.println(f"{this.used}") }
    private function void never() {}
}

function Int64 early(Int64 x) {
    if (x > 1) {
        return 1
        stdio.println("no")
    }
    return 2
}

function void lonely() {}

function void main() {
    Int64 spare = 1
    Int64 written = 1
    written = 2
    Lamp guard = new Lamp()
    Int64 y = early(3)
    if (true) { stdio.println(Path.join("a", "b")) }
    if (y == y) { stdio.println("same") }
    Boolean on = y > 2
    if (on == true) { stdio.println("on") }
    y = y
    try { stdio.println(f"{y / 1}") } catch (RuntimeException e) { }
    try { stdio.println("b") } catch (RuntimeException e) {
        // nothing to do
    }
    Int64 quiet = 1 // lint: ignore
    Int64 loud = 1 // lint: ignore naming
}
"#;
    let line = |s: &str| pos(src, s, 0, 0).0;
    let mut want: Vec<(String, u32)> = [
        ("unused-import", "using io.File"),
        ("unused-private", "idle"),
        ("unused-private", "never"),
        ("unreachable-code", "stdio.println(\"no\")"),
        ("unused-function", "lonely"),
        ("unused-variable", "spare"),
        ("unused-variable", "written = 1"),
        ("constant-condition", "if (true)"),
        ("self-compare", "y == y"),
        ("boolean-literal-compare", "on == true"),
        ("self-assign", "    y = y"),
        ("empty-catch", "y / 1"),
        ("unused-variable", "loud"),
    ]
    .iter()
    .map(|(r, s)| (r.to_string(), line(s)))
    .collect();
    want.sort_by_key(|x| x.1);
    assert_eq!(lints(src), want);
}

/// A module of a program with manual memory management is checked by the rules of that program.
#[test]
fn modules_follow_the_memory_mode_of_their_program() {
    let root = dir().join("manualtest");
    std::fs::create_dir_all(root.join("parts")).unwrap();
    std::fs::write(root.join("app.l2"), "@using sdk 1\n@compiler(MemoryManagement=manual)\nusing parts.Box as Box\nfunction void main() {\n    Box b = new Box()\n}\n").unwrap();
    let part = "@using sdk 1\npublic class Box {\n    private String name = \"a\"\n    public Box() {}\n    public function String get() { return name }\n    public function String other() {\n        String t = name\n        return t\n    }\n}\n";
    let ws = Workspace { roots: vec![root.clone()], ..Default::default() };
    let a = ide::analyze(&root.join("parts/Box.l2"), part, &ws, Want::Refs, None);
    assert!(a.diags.is_empty(), "{:?}", a.diags);
}
