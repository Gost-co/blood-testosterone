//! Build driver: orchestrates the full pipeline
//! read → lex/parse → check → codegen → cc → executable,
//! with caching, diagnostic rendering and subprocess execution.

use crate::cache;
use crate::check::{check, CheckResult};
use crate::codegen::generate;
use crate::diagnostics::Diagnostics;
use crate::parser::parse;
use crate::runtime::PRAGMAS;
use crate::ast::Program;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Outcome of a successful build.
pub struct BuildOutput {
    /// Path to the compiled executable (cached copy).
    pub exe: PathBuf,
    /// Whether the cache was hit (no recompile happened).
    pub cached: bool,
    /// Rendered warnings (already printed too, when `print` was requested).
    pub warnings: String,
}

/// Read a source file into memory.
pub fn read_source(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|e| format!("cannot read {}: {}", path.display(), e))
}

/// Parse and check a source string. On success returns the program and the
/// check result (which may still contain warnings). On error returns the
/// fully rendered diagnostics.
pub fn check_str(file: &str, src: &str) -> Result<(Program, CheckResult), String> {
    let program = parse(file, src).map_err(|diags: Diagnostics| render_diags(&diags, src))?;
    let res = check(&program);
    if res.diagnostics.has_errors() {
        return Err(render_diags(&res.diagnostics, src));
    }
    Ok((program, res))
}

/// Render diagnostics with source excerpts.
pub fn render_diags(diags: &Diagnostics, src: &str) -> String {
    let mut out = String::new();
    for d in &diags.0 {
        out.push_str(&d.render(src));
        out.push('\n');
    }
    out
}

/// Find a C compiler: `$BLOOD_CC`, then `cc`, `gcc`, `clang`.
fn find_cc() -> Option<String> {
    if let Ok(cc) = std::env::var("BLOOD_CC") {
        if !cc.is_empty() {
            return Some(cc);
        }
    }
    for cc in ["cc", "gcc", "clang"] {
        if Command::new(cc)
            .arg("--version")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
        {
            return Some(cc.to_string());
        }
    }
    None
}

/// Compile generated C text into `out_exe`.
///
/// The intermediate files live in a fresh, private (0700 on Unix) temp
/// directory created with exclusive semantics, so a concurrent local user
/// cannot pre-plant symlinks at predictable paths and redirect the write or
/// swap the produced binary (a classic /tmp TOCTOU attack).
pub fn compile_c(c_text: &str, out_exe: &Path, label: &str) -> Result<(), String> {
    let cc = find_cc().ok_or_else(|| "no C compiler found (tried $BLOOD_CC, cc, gcc, clang)".to_string())?;

    let mut dir = None;
    for attempt in 0..64u32 {
        let candidate = std::env::temp_dir().join(format!(
            "blood-build-{}-{}-{}-{}",
            label,
            std::process::id(),
            attempt,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos())
                .unwrap_or(0)
        ));
        match fs::create_dir(&candidate) {
            Ok(()) => {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = fs::set_permissions(&candidate, fs::Permissions::from_mode(0o700));
                }
                dir = Some(candidate);
                break;
            }
            Err(_) => continue,
        }
    }
    let dir = dir.ok_or_else(|| "cannot create private build directory".to_string())?;

    let tmp_c = dir.join("out.c");
    let tmp_exe = dir.join("out.bin");
    let result = (|| {
        fs::write(&tmp_c, c_text).map_err(|e| format!("cannot write {}: {}", tmp_c.display(), e))?;
        let status = Command::new(&cc)
            .arg("-std=gnu11")
            .arg("-O1")
            .arg("-lm")
            .arg("-o")
            .arg(&tmp_exe)
            .arg(&tmp_c)
            .output()
            .map_err(|e| format!("cannot invoke {}: {}", cc, e))?;
        if !status.status.success() {
            let err = String::from_utf8_lossy(&status.stderr);
            return Err(format!("C compilation failed ({}):\n{}", cc, err.trim()));
        }
        fs::rename(&tmp_exe, out_exe).or_else(|_| {
            fs::copy(&tmp_exe, out_exe).map(|_| ()).map_err(|e| format!("cannot move binary: {}", e))
        })
    })();
    let _ = fs::remove_dir_all(&dir);
    result
}

/// Full build pipeline. `path` may be a `.blood` file or a project directory
/// (then `main.blood` inside it is used). With `test_mode` the generated
/// binary runs the `test` blocks instead of `main`.
pub fn build(path: &Path, test_mode: bool) -> Result<BuildOutput, String> {
    let file = resolve_entry(path)?;
    let src = read_source(&file)?;
    let key = cache::key(&src, test_mode);

    if let Some(exe) = cache::lookup(&key) {
        return Ok(BuildOutput { exe, cached: true, warnings: String::new() });
    }

    let (program, res) = check_str(&file.to_string_lossy(), &src)?;
    let warnings = render_diags(&res.diagnostics, &src);
    if !warnings.is_empty() {
        print!("{}", warnings);
    }

    let c_text = format!("{}{}", PRAGMAS, generate(&program, &res, test_mode, &src));
    let out_exe = std::env::temp_dir().join(format!("blood-build-{}-{}", key, std::process::id()));
    compile_c(&c_text, &out_exe, &key)?;
    let exe = cache::store(&key, &c_text, &out_exe).map_err(|e| format!("cache store failed: {}", e))?;
    let _ = fs::remove_file(&out_exe);

    Ok(BuildOutput { exe, cached: false, warnings })
}

/// Resolve the entry file: a directory means `<dir>/main.blood`.
pub fn resolve_entry(path: &Path) -> Result<PathBuf, String> {
    if path.is_dir() {
        let main = path.join("main.blood");
        if main.is_file() {
            return Ok(main);
        }
        return Err(format!("no main.blood in {}", path.display()));
    }
    if path.is_file() {
        return Ok(path.to_path_buf());
    }
    Err(format!("file not found: {}", path.display()))
}

/// Path of the cached generated C for a given entry (for `--emit-c`).
pub fn emit_c_path(file: &Path, test_mode: bool) -> Result<std::path::PathBuf, String> {
    let entry = resolve_entry(file)?;
    let src = read_source(&entry)?;
    Ok(crate::cache::c_path(&crate::cache::key(&src, test_mode)))
}

/// Run a compiled program, inheriting stdio. Returns the exit code.
pub fn run_program(exe: &Path, args: &[String]) -> Result<i32, String> {
    let status = Command::new(exe)
        .args(args)
        .status()
        .map_err(|e| format!("cannot execute {}: {}", exe.display(), e))?;
    Ok(status.code().unwrap_or(1))
}

/// Build in test mode and run the test runner. Returns (passed, failed) from
/// parsing the runner's summary line, or an error string.
pub fn test(path: &Path, seed: Option<u64>) -> Result<(usize, usize), String> {
    let out = build(path, true)?;
    let mut args: Vec<String> = Vec::new();
    if let Some(s) = seed {
        args.push("--seed".to_string());
        args.push(s.to_string());
    }
    let code = run_program(&out.exe, &args)?;
    if code != 0 {
        return Err(format!("tests failed (exit {})", code));
    }
    Ok((0, 0)) // summary is printed by the binary itself
}

/// Scaffold a new project: `<name>/blood.toml`, `<name>/main.blood`, README.
pub fn new_project(name: &str) -> Result<PathBuf, String> {
    if name.is_empty() {
        return Err("project name cannot be empty".to_string());
    }
    if name.len() > 128 {
        return Err("project name too long".to_string());
    }
    if name.contains('/') || name.contains('\\') || name.starts_with('.') || name.starts_with('-') {
        return Err(format!("invalid project name '{}'", name));
    }
    if name == "." || name == ".." {
        return Err(format!("invalid project name '{}'", name));
    }
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.') {
        return Err(format!("invalid project name '{}': use letters, digits, '_' or '-'", name));
    }
    let root = PathBuf::from(name);
    if root.exists() {
        return Err(format!("{} already exists", root.display()));
    }
    fs::create_dir_all(&root).map_err(|e| format!("cannot create {}: {}", root.display(), e))?;

    // Namespace must be a valid identifier path: sanitize `hello-app` -> `hello_app`.
    let ns: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
    let ns = if ns.chars().next().map_or(false, |c| c.is_ascii_digit()) { format!("p{}", ns) } else { ns };

    let toml = format!(
        "[package]\nname = \"{}\"\nversion = \"0.1.0\"\n\n[build]\n# backend = \"c\"\n",
        name
    );
    fs::write(root.join("blood.toml"), toml)
        .map_err(|e| format!("cannot write blood.toml: {}", e))?;

    let main_src = format!(
        "namespace {ns}\n\n\
         pub fn greet(name: str) -> str {{\n    \"hello, $name\"\n}}\n\n\
         pub fn main() needs {{ std.sys.Stdio }} fails {{ std.sys.IoError }} {{\n    \
         std.sys.Stdio.write_out(\"${{greet(\"world\")}}\\n\")?\n}}\n\n\
         test \"greets\" {{\n    assert greet(\"blood\") == \"hello, blood\"\n}}\n",
        ns = ns
    );
    fs::write(root.join("main.blood"), main_src)
        .map_err(|e| format!("cannot write main.blood: {}", e))?;

    let readme = format!(
        "# {}\n\nA Blood project. Run it with:\n\n```sh\nblood run {}\n```\n\n\
         Or, from inside this directory:\n\n```sh\nblood test\nblood run\n```\n",
        name, name
    );
    fs::write(root.join("README.md"), readme).map_err(|e| format!("cannot write README.md: {}", e))?;

    Ok(root)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELLO: &str = r#"
namespace hello

pub fn greet(name: str) -> str {
    "hello, $name"
}

pub fn main() needs { std.sys.Stdio } fails { std.sys.IoError } {
    std.sys.Stdio.write_out("${greet("world")}\n")?
}

test "greets" {
    assert greet("blood") == "hello, blood"
}
"#;

    #[test]
    fn check_ok() {
        let (program, res) = check_str("test.blood", HELLO).expect("should check clean");
        assert_eq!(program.items.is_empty(), false);
        assert!(res.fns.iter().any(|(k, _)| k.ends_with("greet") || k == "greet"));
    }

    #[test]
    fn check_error_renders() {
        let src = "namespace bad\npub fn f() -> Bogus { }\n";
        let err = check_str("test.blood", src).unwrap_err();
        assert!(err.contains("error"), "rendered diagnostics: {}", err);
    }

    #[test]
    fn undeclared_service_is_rejected() {
        let src = "namespace t\npub fn snoop() -> str {\n    std.sys.Fs.read_text(\"/etc/passwd\")?\n}\n";
        let err = check_str("t.blood", src).unwrap_err();
        assert!(err.contains("E0502"), "undeclared std.sys.Fs must be rejected: {}", err);
        assert!(err.contains("std.sys.Fs"), "diagnostic names the service: {}", err);
    }

    #[test]
    fn declared_service_is_accepted() {
        let src = "namespace t\npub fn snoop() -> str needs { std.sys.Fs } {\n    std.sys.Fs.read_text(\"x.txt\")?\n}\n";
        let (_, res) = check_str("t.blood", src).expect("declared capability must pass");
        assert!(!res.diagnostics.has_errors());
    }

    #[test]
    fn memfs_inside_provide_is_accepted() {
        let src = "namespace t\npub fn w() -> str {\n    provide { std.sys.MemFs } {\n        std.sys.MemFs.write_text(\"a.txt\", \"hi\")?\n        std.sys.MemFs.read_text(\"a.txt\")?\n    }\n}\n";
        let (_, res) = check_str("t.blood", src).expect("provided capability must pass");
        assert!(!res.diagnostics.has_errors());
    }

    #[test]
    fn undeclared_fail_is_rejected() {
        let src = "namespace t\nfail Boom\npub fn f() -> u64 {\n    if 1 < 2 { fail Boom }\n    1\n}\n";
        let err = check_str("t.blood", src).unwrap_err();
        assert!(err.contains("E0701"), "undeclared fail must be rejected: {}", err);
    }

    #[test]
    fn declared_fail_is_accepted() {
        let src = "namespace t\nfail Boom\npub fn f() -> u64 fails Boom {\n    if 1 < 2 { fail Boom }\n    1\n}\n";
        let (_, res) = check_str("t.blood", src).expect("declared fail must pass");
        assert!(!res.diagnostics.has_errors());
    }

    #[test]
    fn test_names_are_not_format_strings() {
        // BLOOD_CACHE_DIR is process-global; hold the lock for the whole test.
        let _guard = crate::cache::CACHE_ENV_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        // A test named with printf conversions must be emitted as a printf
        // ARGUMENT, never part of the format string, and must run cleanly.
        let src = "namespace t\npub fn f() -> u64 { 42 }\ntest \"%s%s%s%n%d evil\" { assert f() == 42 }\n";
        let (program, res) = check_str("t.blood", src).expect("should check");
        let c = crate::codegen::generate(&program, &res, true, src);
        assert!(c.contains("printf(\"ok %s\\n\""), "runner must use %s arguments:\n{}",
            c.lines().filter(|l| l.contains("printf(")).take(2).collect::<Vec<_>>().join("\n"));
        assert!(!c.contains("printf(\"ok %s%s%s%n%d evil"), "name must never be inside the format string");

        let dir = std::env::temp_dir().join(format!("blood-fmt-test-{}", std::process::id()));
        std::env::set_var("BLOOD_CACHE_DIR", &dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("evil.blood");
        std::fs::write(&p, src).unwrap();
        let out = build(&p, true).expect("build with hostile test name");
        let code = run_program(&out.exe, &[]).unwrap();
        assert_eq!(code, 0, "hostile test name must not corrupt the runner");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn end_to_end_build_run() {
        // BLOOD_CACHE_DIR is process-global; hold the lock for the whole test.
        let _guard = crate::cache::CACHE_ENV_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let dir = std::env::temp_dir().join(format!("blood-driver-test-{}", std::process::id()));
        std::env::set_var("BLOOD_CACHE_DIR", &dir);
        let p = dir.join("hello.blood");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&p, HELLO).unwrap();

        let out = build(&p, false).expect("build should succeed");
        assert!(!out.cached);
        let code = run_program(&out.exe, &[]).unwrap();
        assert_eq!(code, 0);

        // second build must be a cache hit
        let out2 = build(&p, false).expect("rebuild should succeed");
        assert!(out2.cached);

        // test mode
        test(&p, Some(7)).expect("tests should pass");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
