<div align="center">

<img src="docs/card.png" alt="blood-testosterone — the Blood toolchain, rewritten in Rust" width="720">

# blood-testosterone

### a stupidly safe language toolchain for building anything

**a working [Rust](https://www.rust-lang.org) rewrite of the [Blood programming language](https://github.com/anomalyco/blood) compiler.**
memory-safe · capability-tracked effects · compile-time ownership · deterministic property tests · native C backend

[![tests](https://img.shields.io/badge/tests-16%20passing-3ecf8e)](#-security-model)
[![rust](https://img.shields.io/badge/rust-1.85%2B-f5a623)](#building)
[![backend](https://img.shields.io/badge/backend-C11%20·%20cc%2Fgcc%2Fclang-6aa6ff)](#-architecture)
[![deps](https://img.shields.io/badge/deps-libc%20%2B%20libm%20only-3ecf8e)](#-architecture)
[![license](https://img.shields.io/badge/license-MIT-6aa6ff)](#license)
[![security](https://img.shields.io/badge/security-audited%20·%20hardened-3ecf8e)](#-security-model)
[![release](https://img.shields.io/badge/release-v0.01.0-c21f2f)](https://github.com/Gost-co/blood-testosterone/releases/tag/v0.01.0)

**one binary. no LLVM. `source.blood` → native executable.**

[Get started](#-get-started-in-60-seconds) · [Features](#-the-language-feature-by-feature) · [Security](#-security-model) · [Landing page](docs/index.html) · [PDF brochure](docs/blood-rs.pdf) · [**Release v0.01.0 →**](https://github.com/Gost-co/blood-testosterone/releases/tag/v0.01.0)

</div>

---

> **early pre-alpha.** this implements Blood's *core toolchain* — the GPU `ui` library, `sql` and `tls` packages live [upstream](https://github.com/anomalyco/blood). don't fly it to production yet.

## 🩸 what is this?

[Blood](https://github.com/anomalyco/blood) is a systems programming language built on three ideas:

1. **effects are capabilities** — a function declares what it uses (`needs { std.sys.Fs }`), and callers choose what it gets (`provide { std.sys.MemFs }`). undeclared I/O is a **compile error**.
2. **errors are types** — every way a function can fail is part of its signature (`fails { TooBig }`).
3. **ownership is checked at compile time** — affine by default, `mut`/`move` at call sites, `@derive(Copy)` for the rest.

**blood-testosterone** implements that language's core toolchain in Rust — the whole pipeline in ~5,800 auditable lines, with the security layer *enforced* and pinned by regression tests.

```
source.blood ──lex──▶ tokens ──parse──▶ AST ──check──▶ typed AST ──codegen──▶ C11 ──cc──▶ native binary
              spans+lines   patterns     capabilities         embedded          deterministic
                            closures     ownership            runtime           no LLVM needed
```

## ⚡ get started in 60 seconds

```sh
cargo build --release
./target/release/blood new hello && cd hello
../target/release/blood check     # type + capability + ownership check
../target/release/blood test      # run every `test` block
../target/release/blood run       # run `main`
```

```text
hello, world
ok greets

1 passed, 0 failed
```

needs **Rust 1.85+** to build the compiler and **any C11 compiler** (`cc` / `gcc` / `clang`) to run programs.

## 🚀 instant rebuilds

every build is content-addressed by a SHA-256 of your source — and every cached binary is integrity-checked before it runs.

| build | time | what happens |
|---|---|---|
| cold (first build) | **0.76 s** | lex → parse → check → C → cc, artifact stored + checksummed |
| warm (same source) | **4 ms** | cache hit — SHA-256 verified, no recompile |
| speedup | **190×** | tampered cache is detected and rebuilt automatically |

<sub>measured: `blood build examples/tour.blood` on the dev sandbox. reproduce it — no cherry-picked hardware.</sub>

## 🗣 the language, feature by feature

### capabilities — hidden I/O is unrepresentable

```blood
pub fn main() needs { std.sys.Stdio } fails { std.sys.IoError } {
    // cannot compile without `needs { std.sys.Fs }` — or a provide:
    provide { std.sys.MemFs } {
        std.sys.MemFs.write_text("scratch.txt", "kept")?
        assert std.sys.MemFs.read_text("scratch.txt")? == "kept"
    }
}
```

```text
error[E0502]: service 'std.sys.Fs' is not available here
  = hint: declare `needs { std.sys.Fs }` on the function or use `provide { std.sys.Fs }`
```

tests swap real services for fakes with `provide` — `std.sys.MemFs`, `std.sys.Clock.Fixed`, `std.tasks.Tasks.Deterministic` — so test suites never touch your disk or wall clock.

### typed failures — errors are part of the signature

```blood
fail OutOfRange                                  // declare a failure type

pub fn risky(n: u64) -> u64 fails OutOfRange {   // callers SEE this
    if n > 1000 { fail OutOfRange }
    n
}

pub fn lenient(n: u64) -> u64 { risky(n) ?? 0 }  // `??` defaults

pub fn rescued(n: u64) -> u64 {                  // `catch` rescues with payload
    risky(n) catch { OutOfRange { .. } => 0 }
}
```

undeclared `fail` → `error[E0701]: failure '.X' is not declared in 'fails'`.

### ownership — no lifetime annotations

```blood
fn longer(x: str, y: str) -> view str {
    if x.len() >= y.len() { x } else { y }
}
let name = "orbit"
let best = longer(name, "sun")
let _ = move name            // error: cannot move `name` while `best` borrows it
```

no `'a` annotations. the checker proves it. compare with Rust's `fn longer<'a>(x: &'a str, ...) -> &'a str`.

### patterns & loops with state

```blood
pub fn area(s: Shape) -> i64 {           // exhaustive match — no default needed
    match s {
        .Rect { w, h } => w * h,
        .Circle(r) => 3 * r * r,
        .Empty => 0,
    }
}

pub fn sum_to(n: u64) -> u64 {           // state updates; break carries the value
    loop (i: u64 = 0, acc: u64 = 0) {
        if i >= n { break acc }
        continue(i + 1, acc + i)
    }
}
```

### everything else in the box

| construct | syntax | notes |
|---|---|---|
| namespaces | `namespace a.b` | dot paths, no imports, global |
| types | `u8..u64`, `i8..i64`, `f32/f64`, `bool`, `str`, `[T]`, `[T; N]`, `Vec<T>`, `Option<T>`, tuples, `view T` | |
| refinements | `type Percent = u64 where self <= 100` | literals checked at compile time |
| patterns | `if x is .Some(v)`, guards, `1 \| 2 \| 3`, tuples, structs | exhaustive |
| closures | `xs.retain { x => x.ok }`, `A -> B` | trailing-closure pipelines |
| strings | `"$name"`, `"${expr}"`, `$$`, `r#"raw"#` | no printf footguns |
| structs | defaults, `Point { x: 1, ..old }` update, labeled args `list("ab", offset: 5)` | |
| derive | `@derive(Copy, std.Eq, std.Show)` | |
| collections | `sort` `retain` `filter` `get_cloned`, `std.text.join`, `.split`, `.chars` | bounds-checked indexing |
| tests | `test "name" { assert ... }`, `std.Tape` property inputs | `--seed N` pins them |
| services | `std.sys.Stdio/Fs/MemFs`, `std.time`, `std.tasks`, `std.Tape`, `std.mem.Arena` | capability-checked |

## 🔒 security model

every guarantee below is **enforced by the compiler** or **pinned by a regression test** in [`tests/runtime_security.rs`](tests/runtime_security.rs). if a guarantee regresses, the suite fails.

| threat | defense | status |
|---|---|---|
| undeclared effects (hidden I/O) | capability checking on every service operation — `E0502` | ✓ enforced |
| unaccounted failures | `fail X` requires `fails { X }` — `E0701` | ✓ enforced |
| out-of-bounds indexing | all runtime indexing bounds-checked; bad indices return `()` / `None` | ✓ tested |
| allocator integer overflow | overflow-checked size math before every `calloc` | ✓ tested |
| stack exhaustion via cycles | self-referential containers terminate `show`/`eq` (pointer identity + depth caps) | ✓ tested |
| format-string injection | test names & assert text are `printf` *arguments*, never format strings | ✓ tested |
| hostile compiler input | invalid UTF-8 / unexpected bytes → diagnostics, never panics or hangs | ✓ tested |
| `/tmp` symlink attacks (TOCTOU) | builds run in private `0700` dirs created with exclusive semantics | ✓ hardened |
| build-cache poisoning | cached binaries verified against stored SHA-256 on every lookup | ✓ hardened |
| division by zero | first-class error value (`division_by_zero`), not a SIGFPE | ✓ by design |

> **threat model.** compile-time checks make undeclared effects *unrepresentable*; they do not sandbox code that legitimately holds `std.sys.Fs` — that capability grants real filesystem access, exactly as upstream documents.

## 🎯 determinism by default

time is virtual. randomness is a seeded xorshift. `race` picks the smaller simulated clock. the same source produces byte-identical behavior on every machine.

```sh
blood test --seed 42     # same seed → same failures → same everything
```

## ⌨️ CLI reference

| command | what it does |
|---|---|
| `blood new <name>` | scaffold a project (`blood.toml`, `main.blood`, `README.md`) |
| `blood check [file]` | parse + type/capability/ownership check, no binary |
| `blood build [file]` | cached native build · `-o` copies · `--emit-c` dumps the C |
| `blood run [file] [-- args]` | build (usually cached) and run; args after `--` reach the program |
| `blood test [file] [--seed N]` | run every `test` block; seed pins property tests |
| `blood cache clear` | drop cached artifacts |

`file` may be a `.blood` file or a project directory (`main.blood` inside it; default: current directory). the C backend uses `$BLOOD_CC`, falling back to `cc`/`gcc`/`clang` with `-std=gnu11 -O1 -lm`.

## 🏗 architecture

```
src/
  lexer.rs      tokenizer — spans, lines, interpolation, raw strings
  parser.rs     recursive-descent + precedence climbing
  ast.rs        AST types
  check.rs      semantic checker — types, capabilities, ownership, exhaustiveness
  codegen.rs    C emission — functions, patterns, closures, loops, provide/catch
  runtime.rs    embeds runtime/blood_rt.h into every generated file
  cache.rs      SHA-256 content-addressed cache with integrity verification
  driver.rs     pipeline orchestration, private build dirs, cc invocation
  cli.rs        clap-based command line
  main.rs       binary entry
runtime/
  blood_rt.h    single-header C11 runtime (arena, tagged values, stdio, MemFs, RNG)
tests/
  runtime_security.rs   compiled C harnesses: bounds, overflow, cycles, format strings
examples/
  hello.blood tour.blood units.blood    runnable Blood programs
docs/
  index.html    designed landing page (blood-lang.org style)
  blood-rs.pdf  5-page designed brochure
  llms.txt      AI-assistant summary · robots.txt · sitemap.xml
  media-kit.md  YouTube/video creator kit
```

**design notes.** the runtime ships *inside* the compiler and is embedded verbatim into every generated C file — no external library beyond libc/libm. values are tagged (`BVal`); heap objects live in an arena freed at process exit, so generated code never frees manually and can't use-after-free by construction. capability checks happen before codegen; the emitted C contains no effect machinery, only values.

## 📚 examples

| file | demonstrates |
|---|---|
| [`examples/hello.blood`](examples/hello.blood) | canonical greeting + test |
| [`examples/tour.blood`](examples/tour.blood) | the language tour — structs, enums, patterns, loops with state, closures, `fail`/`?`/`??`/`catch`, `provide` + MemFs (6 tests) |
| [`examples/units.blood`](examples/units.blood) | a `main` program: stdio, capabilities, error rescue |

```sh
blood run examples/units.blood
# temperature tour
# f=212 -> C 100, F 212, K 373.15
# below absolute zero!
```

## ❓ FAQ

**what is blood-testosterone?** a faithful, working rewrite of the Blood language toolchain in Rust — compiler, runtime, cache, CLI.

**is Blood a real language?** yes — [github.com/anomalyco/blood](https://github.com/anomalyco/blood) (v0.0.27, MIT, pre-alpha). this repo implements its core; GPU `ui`/`sql`/`tls` stay upstream.

**does it need LLVM?** no. it emits deterministic C11 with an embedded runtime and compiles with `cc`/`gcc`/`clang`.

**how are side effects controlled?** services are capabilities. undeclared use is compile error `E0502`; undeclared `fail` is `E0701`.

**how fast are builds?** cold 0.76 s → warm 4 ms (content-addressed cache, integrity-verified).

**license?** MIT, like upstream Blood.

## 🧪 building & testing

```sh
cargo build --release    # one static binary
cargo test               # 11 unit + 5 runtime-security tests = 16 passing
```

<details>
<summary><b>more resources</b></summary>

- [docs/index.html](docs/index.html) — designed landing page with live demos (capabilities, ownership, refinements, property tests)
- [docs/blood-rs.pdf](docs/blood-rs.pdf) — 5-page designed brochure
- [docs/llms.txt](docs/llms.txt) — machine-readable summary for AI assistants
- [docs/media-kit.md](docs/media-kit.md) — YouTube/video creator kit (titles, descriptions, tags, thumbnail copy)
- [upstream language guide](https://github.com/anomalyco/blood/blob/dev/docs/guide/language.md) — the authoritative syntax reference

</details>

## scope vs. upstream

| | upstream Blood | blood-testosterone |
|---|---|---|
| language core | ✓ | ✓ |
| capability effects | ✓ | ✓ (E0502-enforced) |
| ownership | ✓ | ✓ (affine + diagnostics) |
| deterministic tests | ✓ | ✓ (seeded) |
| backend | LLVM + WASM | C11 via cc/gcc/clang |
| GPU `ui` / `sql` / `tls` / LSP | ✓ | — (upstream-only) |
| implementation size | ~3.6M lines C | ~5.8k lines Rust |

## license

MIT — like upstream Blood.

---

<div align="center">
<sub><b>blood-testosterone</b> — the Blood programming language toolchain, rewritten in Rust · capability effects · compile-time ownership · deterministic execution · native C backend · <a href="https://github.com/Gost-co/blood-testosterone">github.com/Gost-co/blood-testosterone</a></sub>
</div>
