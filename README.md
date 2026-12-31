<div align="center">

<img src="docs/logo.svg" width="120" alt="blood-rs" onerror="this.style.display='none'">

# blood-rs

**A Rust rewrite of the [Blood](https://github.com/anomalyco/blood) programming language toolchain**

Capability-tracked effects · compile-time ownership · deterministic execution · native C backend

[![build](https://img.shields.io/badge/build-passing-brightgreen)](#)
[![tests](https://img.shields.io/badge/tests-16%20passing-brightgreen)](#)
[![rust](https://img.shields.io/badge/rust-1.85%2B-orange)](#)
[![backend](https://img.shields.io/badge/backend-C11%20%2B%20gcc-blue)](#)
[![license](https://img.shields.io/badge/license-MIT-informational)](#)
[![security](https://img.shields.io/badge/security-audited%20%2B%20hardened-success)](#-security-model)

*One binary. No dependencies. `source.blood` → native executable.*

</div>

---

## Why

[Blood](https://github.com/anomalyco/blood) is a systems language built on a simple idea: **security is a type system problem**. Effects are capabilities you declare (`needs { std.sys.Fs }`), errors are values you account for (`fails { TooBig }`), and ownership is checked at compile time. This project is a faithful, working rewrite of that core toolchain in Rust — the whole compiler ships as a single static binary with an embedded runtime, no external dependencies beyond libc/libm.

```
source.blood ─▶ lex ─▶ parse ─▶ check ─▶ codegen ─▶ cc ─▶ native binary
                 │        │         │          │
              spans    AST +      types,     C11 with
              + lines  patterns   effects,   embedded
                                  ownership  runtime
```

## Quick start

```sh
cargo build --release
./target/release/blood new hello && cd hello
../target/release/blood check     # type-check, capability-check, ownership-check
../target/release/blood test      # run every `test` block
../target/release/blood run       # run `main`
```

```
hello, world
ok greets

1 passed, 0 failed
```

## The language in one screen

```blood
namespace demo

@derive(Copy, std.Eq, std.Show)
struct Point { x: i64, y: i64 }

enum Shape {
    .Rect { w: i64, h: i64 },
    .Circle(i64),
    .Empty,
}

fail OutOfRange                       // declared failure type

pub fn area(s: Shape) -> i64 {        // exhaustive match, no default needed
    match s {
        .Rect { w, h } => w * h,
        .Circle(r) => 3 * r * r,
        .Empty => 0,
    }
}

pub fn sum_to(n: u64) -> u64 {        // loops carry state, break carries the value
    loop (i: u64 = 0, acc: u64 = 0) {
        if i >= n { break acc }
        continue(i + 1, acc + i)
    }
}

pub fn evens(mut xs: Vec<u64>) -> Vec<u64> {   // trailing-closure pipelines
    xs.retain { x => x % 2 == 0 }
    xs
}

pub fn risky(n: u64) -> u64 fails OutOfRange { // failures are part of the signature
    if n > 1000 { fail OutOfRange }
    n
}

pub fn lenient(n: u64) -> u64 {       // `??` default, `catch` rescue
    risky(n) ?? 0
}

pub fn main() needs { std.sys.Stdio } fails { std.sys.IoError } {
    std.sys.Stdio.write_out("sum: ${sum_to(5)}\n")?   // string interpolation + `?`
}
```

| Construct | Syntax |
|---|---|
| Namespaces | `namespace a.b` — dot paths, no imports, global |
| Types | `u8..u64`, `i8..i64`, `f32/f64`, `bool`, `str`, `[T]`, `[T; N]`, `Vec<T>`, `Option<T>`, tuples, `view T` |
| Capabilities | `needs { std.sys.Fs }`, `provide { std.sys.MemFs } { .. }` |
| Failures | `fail E`, `fails { E }`, `fail E`, `?`, `??`, `catch { E { .. } => v }` |
| Ownership | affine by default; `mut` / `move` at call sites; `@derive(Copy)`; `linear` |
| Patterns | `if x is .Some(v)`, exhaustive `match`, guards, or-patterns, tuples |
| Loops | `for i in 0..n`, `for x in mut xs`, `loop (i: u64 = 0) { continue(..) / break val }` |
| Closures | `xs.filter { x => x.ok }`, `A -> B` types, `from { .. }` captures |
| Strings | `"$name"`, `"${expr}"`, `$$`, `r#"raw"#` |
| Refinements | `type Percent = u64 where self <= 100` |

## Security model

Blood's headline feature — **capabilities as types** — is enforced by this rewrite, not just declared. The checker proves every effect before codegen runs:

| Guarantee | Enforcement | Diagnostic |
|---|---|---|
| No undeclared I/O | every `std.sys.*` / `std.tasks.*` / `std.time.*` / `std.Tape` operation must have its service in `needs` or inside a `provide` scope | `E0502 service 'std.sys.Fs' is not available here` |
| No unaccounted failures | `fail X` requires `X` in the function's `fails` list | `E0701 failure '.X' is not declared in 'fails'` |
| No use-after-move | affine ownership state machine on every binding | `E04xx` diagnostics |
| No partial matches | exhaustive `match` over every variant | non-exhaustive diagnostics |
| No OOB in the runtime | all indexing bounds-checked; negative and huge indices return `()` / `None` instead of reading memory | runtime regression tests |
| No allocator overflow | every size computation is overflow-checked before `calloc`; oversized requests fail with an error value | `b_size_add_ok` / `b_size_mul_ok` |
| No runaway recursion in `show`/`eq` | self-referential containers (`xs.push(xs)`) terminate via pointer-identity + depth guards | runtime regression tests |
| No format-string injection | test names and assert text are emitted as `printf` *arguments*, never as format strings | `test "%s%n"` regression test |
| No compiler crash on hostile input | invalid UTF-8, unexpected characters, malformed programs produce diagnostics, not panics or hangs | lexer/parser tests |
| No `/tmp` symlink attacks | builds happen in private `0700` directories created with exclusive semantics | driver hardening |
| No cache poisoning | cached binaries are verified against a stored SHA-256 on every lookup; artifact dirs are `0700` | cache integrity tests |

> **Threat model notes.** Compile-time capability checks make undeclared effects *unrepresentable*; they do not sandbox a program that legitimately holds `std.sys.Fs` — file access is real filesystem access, exactly as upstream Blood documents. Deterministic simulation (time, RNG, scheduling) makes property tests reproducible via `blood test --seed N`.

## Deterministic by default

`std.time.millis`, `std.Tape.pick` and `std.tasks.race` are simulated: the clock is virtual, the RNG is a seeded xorshift, and `race` picks the task with the smaller simulated clock. The same source produces byte-identical behavior across runs — unless you opt out of determinism.

```sh
blood test --seed 42        # pin randomized (std.Tape) property tests
```

## CLI

```
blood new <name>            scaffold a project (blood.toml, main.blood, README.md)
blood check [file]          parse + type/capability/ownership check only
blood build [file]          build a native binary (content-addressed cache; -o, --emit-c)
blood run [file] [-- args]  build + run; args after `--` go to the program
blood test [file] [--seed]  build in test mode, run every `test` block
blood cache clear           drop all cached artifacts
```

`file` may be a `.blood` file or a project directory (then `main.blood` inside it is used; default is the current directory). The C backend invokes `$BLOOD_CC`, falling back to `cc` / `gcc` / `clang` with `-std=gnu11 -O1 -lm`. Builds are cached by a SHA-256 of (source, mode, compiler tag) — a rebuild of unchanged source is free.

## Architecture

```
src/
  lexer.rs      tokenizer — spans, line tracking, interpolation, raw strings
  parser.rs     recursive-descent + precedence climbing, closure/match/loop syntax
  ast.rs        AST types
  check.rs      semantic checker — types, effects, capabilities, ownership, exhaustiveness
  codegen.rs    C emission — functions, patterns, closures, loops, provide/catch lowering
  runtime.rs    embeds runtime/blood_rt.h into every generated file
  cache.rs      SHA-256 content-addressed artifact cache with integrity verification
  driver.rs     pipeline orchestration, private build dirs, compiler invocation
  cli.rs        clap-based command line
  main.rs       binary entry
runtime/
  blood_rt.h    single-header C11 runtime (arena, tagged values, stdio, MemFs, RNG)
tests/
  runtime_security.rs  compiled C harnesses: bounds, overflow, cycles, format strings
```

**Design notes.** The runtime ships *inside* the compiler and is embedded verbatim into every generated C file — no external library beyond libc/libm. Values are tagged (`BVal`), heap objects live in an arena freed at process exit, so generated code never frees manually and can never use-after-free by construction. Capability checks happen before codegen; the emitted C contains no effect machinery, only the values.

## Examples

| File | Demonstrates |
|---|---|
| [`examples/hello.blood`](examples/hello.blood) | canonical greeting + test |
| [`examples/tour.blood`](examples/tour.blood) | the language tour — structs, enums, patterns, loops with state, closures, `fail`/`?`/`??`/`catch`, `provide` + MemFs (6 tests) |
| [`examples/units.blood`](examples/units.blood) | a `main` program with stdio, capabilities, error rescue |

```sh
blood run examples/units.blood
# temperature tour
# f=212 -> C 100, F 212, K 373.15
# below absolute zero!
```

## Scope vs. upstream

This rewrite ports the **core toolchain** faithfully — the advertised `blood new && blood test && blood run` flow, the language reference, effects, ownership — but not the full 3.6M-line C repository. The GPU `ui` library, `sql`/`bsqlite`, TLS/crypto packages, LSP and the package catalog are out of scope. There is no LLVM/wasm backend here (none available in the build environment); the native C backend fills that role.

## Building

```sh
cargo build --release        # ~4 min from clean, single `blood` binary
cargo test                   # 11 unit + 5 runtime-security tests
```

Requires Rust 1.85+ (only to build the compiler) and any C11 compiler (only to run programs).

## License

MIT, like upstream Blood.

<div align="center">
<sub>blood-rs — the Blood toolchain, rewritten in Rust. Crafted with care; audited before shipping.</sub>
</div>
