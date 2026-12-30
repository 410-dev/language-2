//! Differential tests (spec 15.3): every program in `tests/programs` is run on each backend and
//! must produce the expected stdout / stderr / exit code. The tree-walking interpreter's output
//! is the reference. Programs in `tests/errors` must fail to compile with the given message.

use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("tests")
}

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_language-2")
}

fn programs() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(root().join("programs"))
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().map(|e| e == "l2").unwrap_or(false) && p.with_extension("out").exists())
        .collect();
    v.sort();
    v
}

fn expected_exit(src: &str) -> i32 {
    src.lines().find_map(|l| l.trim().strip_prefix("// expect-exit:").map(|v| v.trim().parse().unwrap())).unwrap_or(0)
}

fn native_available() -> bool {
    Command::new(bin()).args(["doctor", "--quiet"]).status().map(|s| s.success()).unwrap_or(false)
}

fn run_backend(backend: &str) {
    let mut failures = Vec::new();
    for p in programs() {
        let src = std::fs::read_to_string(&p).unwrap();
        if backend == "compiler" && src.contains("@compiler(MemoryManagement=manual)") && src.contains("useAfterFree") {
            // invalid memory access is undefined behaviour in native code (spec 15.3)
            continue;
        }
        let mut cmd = Command::new(bin());
        cmd.args(["run", "--backend", backend]).arg(&p).env("L2_SEED", "7");
        let input = std::fs::read(p.with_extension("in")).unwrap_or_default();
        cmd.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
        let mut child = cmd.spawn().unwrap();
        {
            use std::io::Write;
            let mut stdin = child.stdin.take().unwrap();
            let _ = stdin.write_all(&input);
        }
        let out = child.wait_with_output().unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
        let stderr = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
        let want = std::fs::read_to_string(p.with_extension("out")).unwrap().replace("\r\n", "\n");
        let code = out.status.code().unwrap_or(-1);
        let mut ok = stdout == want && code == expected_exit(&src);
        if let Ok(err) = std::fs::read_to_string(p.with_extension("err")) {
            ok &= stderr.trim_end() == err.replace("\r\n", "\n").trim_end();
        }
        if !ok {
            failures.push(format!("{} [{}] exit={}\n--- stdout ---\n{}\n--- stderr ---\n{}", p.display(), backend, code, stdout, stderr));
        }
    }
    assert!(failures.is_empty(), "{} failure(s):\n{}", failures.len(), failures.join("\n\n"));
}

#[test]
fn interpreter() {
    run_backend("interpreter");
}

#[test]
fn bytecode_vm() {
    run_backend("bytecode");
}

#[test]
fn native_compiler() {
    if !native_available() {
        eprintln!("skipping native tests: LLVM tools (llc) or a linker were not found");
        return;
    }
    run_backend("compiler");
}

#[test]
fn compile_errors() {
    let mut failures = Vec::new();
    let mut files: Vec<PathBuf> = std::fs::read_dir(root().join("errors"))
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().map(|e| e == "l2").unwrap_or(false))
        .collect();
    files.sort();
    for p in files {
        let src = std::fs::read_to_string(&p).unwrap();
        let want = src.lines().next().and_then(|l| l.strip_prefix("// error: ")).expect("first line must be `// error: ...`").trim().to_string();
        let out = Command::new(bin()).arg("check").arg(&p).output().unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        if out.status.success() || !stderr.contains(&want) {
            failures.push(format!("{}: expected error containing {:?}, got:\n{}", p.display(), want, stderr));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Draws a scripted scene with the `game` library on SDL's off-screen driver (spec 14.18): the
/// output and the pictures must be the same on every backend. Skipped where SDL 3 is missing.
#[test]
fn game_library() {
    let dir = root().join("game");
    let want = std::fs::read_to_string(dir.join("scene.out")).unwrap().replace("\r\n", "\n");
    let mut pictures: Vec<Vec<u8>> = Vec::new();
    for backend in ["interpreter", "bytecode", "compiler"] {
        if backend == "compiler" && !native_available() {
            continue;
        }
        let png = std::env::temp_dir().join(format!("l2-scene-{}-{}.png", backend, std::process::id()));
        let out = Command::new(bin())
            .args(["run", "--backend", backend, "scene.l2"])
            .arg(&png)
            .current_dir(&dir)
            .env("SDL_VIDEODRIVER", "dummy")
            .env("SDL_AUDIODRIVER", "dummy")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        if stderr.contains("library 'SDL3' was not found") || stderr.contains("was not found in library 'SDL3'") {
            eprintln!("skipping the game library test: SDL 3.4 was not found");
            return;
        }
        assert!(out.status.success(), "[{}] {}", backend, stderr);
        assert_eq!(String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"), want, "[{}]", backend);
        pictures.push(std::fs::read(&png).unwrap());
        let _ = std::fs::remove_file(&png);
    }
    assert!(pictures.windows(2).all(|p| p[0] == p[1]), "the backends draw different pictures");
}

/// Plays scripted games with the `game.world` engine (spec 14.19), without a window.
#[test]
fn game_world() {
    play_without_window("world");
}

/// Attacks, projectiles, effects and clips of the same engine.
#[test]
fn game_combat() {
    play_without_window("combat");
}

fn play_without_window(name: &str) {
    let dir = root().join("game");
    let want = std::fs::read_to_string(dir.join(format!("{}.out", name))).unwrap().replace("\r\n", "\n");
    for backend in ["interpreter", "bytecode", "compiler"] {
        if backend == "compiler" && !native_available() {
            continue;
        }
        let project = std::env::temp_dir().join(format!("l2-{}-{}-{}", name, backend, std::process::id()));
        std::fs::create_dir_all(&project).unwrap();
        let out = Command::new(bin()).args(["run", "--backend", backend]).arg(format!("{}.l2", name)).arg(&project).current_dir(&dir).output().unwrap();
        let _ = std::fs::remove_dir_all(&project);
        assert!(out.status.success(), "[{}] {}", backend, String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"), want, "[{}]", backend);
    }
}

fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        if e.path().is_dir() {
            copy_dir(&e.path(), &to.join(e.file_name()));
        } else {
            std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
        }
    }
}

/// The editor's project files, changed by two windows at once: no window is opened.
#[test]
fn game_editor_files() {
    let repo = root().join("..");
    let temp = std::env::temp_dir().join(format!("l2-project-{}", std::process::id()));
    copy_dir(&repo.join("game-editor/app"), &temp.join("editor/app"));
    copy_dir(&repo.join("examples/topdown"), &temp.join("topdown"));
    std::fs::copy(root().join("game/project.l2"), temp.join("editor/project.l2")).unwrap();
    let out = Command::new(bin()).args(["run", "--backend", "bytecode"]).arg(temp.join("editor/project.l2")).arg(temp.join("topdown")).output().unwrap();
    let _ = std::fs::remove_dir_all(&temp);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let want = std::fs::read_to_string(root().join("game/project.out")).unwrap().replace("\r\n", "\n");
    assert_eq!(String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"), want);
}

/// Runs a window of the editor with recorded input on a copy of the example game; `args` follow
/// the program, with "@" for the copy. None where SDL 3 or a font is missing.
fn use_editor(program: &str, replay: &str, args: &[&str]) -> Option<std::path::PathBuf> {
    let repo = root().join("..");
    let project = std::env::temp_dir().join(format!("l2-{}-{}", replay, std::process::id()));
    copy_dir(&repo.join("examples/topdown"), &project);
    let out = Command::new(bin())
        .args(["run", "--backend", "bytecode"])
        .arg(repo.join("game-editor").join(program))
        .args(args.iter().map(|a| a.replace('@', project.to_str().unwrap())))
        .arg("--replay")
        .arg(root().join(format!("game/{}.replay", replay)))
        .env("SDL_VIDEODRIVER", "dummy")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    if stderr.contains("SDL3'") || stderr.contains("no usable font") {
        eprintln!("skipping the test of {}: SDL 3.4 or a font was not found", program);
        let _ = std::fs::remove_dir_all(&project);
        return None;
    }
    assert!(out.status.success(), "{}", stderr);
    Some(project)
}

/// Uses the game editor: changes values of an entity and an attack, paints blocks, saves, and
/// plays.
#[test]
fn game_editor() {
    let Some(project) = use_editor("Editor.l2", "editor", &["@"]) else { return };
    let read = |f: &str| std::fs::read_to_string(project.join(f)).unwrap();
    let before = std::fs::read_to_string(root().join("../examples/topdown/worlds/village.json")).unwrap();
    let (slime, village, slash) = (read("entities/slime.json"), read("worlds/village.json"), read("attacks/slash.json"));
    let _ = std::fs::remove_dir_all(&project);
    assert!(slime.contains("\"health\": 11"), "{}", slime);
    assert!(slash.contains("\"damage\": 9"), "{}", slash);
    let tile = |w: &str| w.matches(",6").count();
    assert!(tile(&village) > tile(&before), "no trees were painted");
}

/// Uses the animation editor: makes a frame longer, adds one, moves one, gives it an event,
/// takes that back and does it again, and makes a new clip.
#[test]
fn game_animation_editor() {
    let Some(project) = use_editor("AnimationEditor.l2", "animation", &["@", "player"]) else { return };
    let player = std::fs::read_to_string(project.join("entities/player.json")).unwrap();
    let _ = std::fs::remove_dir_all(&project);
    let slash = &player[player.find("\"slash\"").unwrap()..];
    let frames: Vec<&str> = slash.lines().filter(|l| l.contains("\"column\"")).take(5).map(|l| l.trim().trim_end_matches(',')).collect();
    let want = [
        r#"{"column": 3, "time": 0.13, "event": ""}"#,
        r#"{"column": 1, "time": 0.06, "event": "hit"}"#,
        r#"{"column": 2, "time": 0.08, "event": ""}"#,
        r#"{"column": 3, "time": 0.1, "event": ""}"#,
        r#"{"column": 0, "time": 0.13, "event": "hit"}"#,
    ];
    assert_eq!(frames, want, "{}", player);
    assert!(player.contains("\"attack\": {"), "{}", player);
}

/// Uses the image editor on a sheet of frames: removes one, moves one and draws. The clips of
/// the entity follow.
#[test]
fn game_frame_editor() {
    let Some(project) = use_editor("ImageEditor.l2", "frames", &["@/textures/slime.png", "--entity", "slime"]) else { return };
    let slime = std::fs::read_to_string(project.join("entities/slime.json")).unwrap();
    let png = std::fs::read(project.join("textures/slime.png")).unwrap();
    let _ = std::fs::remove_dir_all(&project);
    assert!(slime.contains("\"frames\": 6"), "{}", slime);
    let columns: Vec<&str> = slime.lines().filter_map(|l| l.split("\"column\": ").nth(1)).map(|l| &l[..1]).collect();
    // idle, walk, attack, hurt, die
    assert_eq!(columns.join(""), "550152234", "{}", slime);
    // the width in the header of the PNG file
    assert_eq!(u32::from_be_bytes(png[16..20].try_into().unwrap()), 96);
}

/// Uses the code editor: completes a value of the needed type and a method, saves, and debugs
/// the program with a conditional breakpoint, a step and a second breakpoint. The program writes
/// down how far it came.
#[test]
fn code_editor() {
    let project = std::env::temp_dir().join(format!("l2-code-{}", std::process::id()));
    std::fs::create_dir_all(&project).unwrap();
    let src = r#"@using sdk 1

using io.File as File

function void main(String[] args) {
    String name = "a"
    Int64 total = 1
    //
    for (Int64 i = 0; i < 9; i += 1) {
        total += i
        File.writeText("loop.txt", f"{i}")
    }
    File.writeText("after.txt", name + word)
    File.writeText("last.txt", f"{more}")
}
"#;
    std::fs::write(project.join("main.l2"), src).unwrap();
    let out = Command::new(bin())
        .args(["run", "--backend", "bytecode"])
        .arg(root().join("../game-editor/CodeEditor.l2"))
        .arg(&project)
        .arg("--replay")
        .arg(root().join("game/code.replay"))
        .env("SDL_VIDEODRIVER", "dummy")
        // its list of recent projects
        .env("XDG_CONFIG_HOME", project.join("config"))
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    let read = |f: &str| std::fs::read_to_string(project.join(f)).unwrap_or_default();
    let (code, loops, after, last) = (read("main.l2"), read("loop.txt"), read("after.txt"), read("last.txt"));
    let _ = std::fs::remove_dir_all(&project);
    if stderr.contains("SDL3'") || stderr.contains("no usable font") {
        eprintln!("skipping the test of the code editor: SDL 3.4 or a font was not found");
        return;
    }
    assert!(out.status.success(), "{}", stderr);
    assert!(code.contains("    Int64 more = total\n    String word = name.trim()\n"), "{}", code);
    // stopped at i == 2 and stepped on to the line that writes; then went on to the second breakpoint
    assert_eq!((loops.as_str(), after.as_str(), last.as_str()), ("8", "aa", ""), "{}", code);
}
