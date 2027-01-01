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
[![license](https://img.shields.io/badge/license-MIT-6aa6ff)](#-license)
[![security](https://img.shields.io/badge/security-audited%20·%20hardened-3ecf8e)](#-security-model)
[![release](https://img.shields.io/badge/release-v0.01.0-c21f2f)](https://github.com/Gost-co/blood-testosterone/releases/tag/v0.01.0)
[![CI](https://img.shields.io/github/actions/workflow/status/Gost-co/blood-testosterone/ci.yml?branch=main)](https://github.com/Gost-co/blood-testosterone/actions/workflows/ci.yml)
[![playground](https://img.shields.io/badge/playground-try%20online-ff4d5e)](https://blood-testosterone.vercel.app/#playground)

**one binary. no LLVM. `source.blood` → native executable.**

[**🌐 Website**](https://blood-testosterone.vercel.app) · [Get started](#-get-started-in-60-seconds) · [Features](#-the-language-feature-by-feature) · [Security](#-security-model) · [PDF brochure](docs/blood-rs.pdf) · [**Release v0.01.0 →**](https://github.com/Gost-co/blood-testosterone/releases/tag/v0.01.0)

</div>

---

> [!WARNING]
> **early pre-alpha.** this implements Blood's *core toolchain* — the GPU `ui` library, `sql` and `tls` packages live [upstream](https://github.com/anomalyco/blood). don't fly it to production yet.

> [!NOTE]
> **in one sentence:** blood-testosterone is an open-source (MIT) Rust implementation of the Blood programming language compiler — a memory-safe systems language with capability-based effects (`needs` / `provide`), compile-time ownership without lifetime annotations, typed failures, deterministic property testing, and a native C backend that needs no LLVM.

**contents:** [what is this?](#-what-is-this) · [get started](#-get-started-in-60-seconds) · [instant rebuilds](#-instant-rebuilds) · [language features](#-the-language-feature-by-feature) · [security model](#-security-model) · [determinism](#-determinism-by-default) · [CLI reference](#-cli-reference) · [architecture](#-architecture) · [examples](#-examples) · [FAQ](#-faq--plain-answers-for-humans-and-ai) · [scope vs upstream](#-scope-vs-upstream) · [license](#-license)

## 🩸 what is this?

[Blood](https://github.com/anomalyco/blood) is a systems programming language built on three ideas. **blood-testosterone** is a complete, working implementation of its core toolchain in Rust — the whole pipeline in ~5,800 auditable lines, with the security layer *enforced by the compiler* and pinned by regression tests.

| | the idea | you write | so the compiler enforces |
|:-:|---|---|---|
| ① | **effects are capabilities** | `needs { std.sys.Fs }` | hidden I/O is a **compile error** (`E0502`) — a function cannot touch the disk, network, clock or RNG unless it declares it |
| ② | **errors are types** | `fails { TooBig }` | every way a function can fail is part of its signature (`E0701`) — callers can't be surprised |
| ③ | **ownership is compile-time** | `move name` | use-after-move is rejected before your program ever runs — with **zero lifetime annotations** |

**the pipeline, at a glance:**

```mermaid
flowchart LR
    S["📄 source.blood"] --> L["lexer<br/>spans · interpolation"]
    L --> P["parser<br/>patterns · closures"]
    P --> C["checker<br/>capabilities · ownership<br/>exhaustiveness"]
    C --> G["codegen<br/>deterministic C11"]
    G --> B["cc / gcc / clang"]
    B --> N["⚡ native binary<br/>libc + libm only"]
    K[("SHA-256 cache<br/>0.76 s → 4 ms")] -. warm hit .-> N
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

> [!TIP]
> **requirements:** Rust 1.85+ to build the compiler, and any C11 compiler — `cc`, `gcc` or `clang` — to run programs. that's the whole toolchain.

## 🚀 instant rebuilds

every build is content-addressed by a SHA-256 of your source — and every cached binary is integrity-checked before it runs.

| build | time | what happens |
|:---|:-:|---|
| 🧊 cold (first build) | **0.76 s** | lex → parse → check → C → cc; artifact stored + checksummed |
| 🔥 warm (same source) | **4 ms** | cache hit — SHA-256 verified, no recompile |
| ⚡ speedup | **190×** | tampered cache is detected and rebuilt automatically |

<sub>measured: `blood build examples/tour.blood` on the dev sandbox. reproduce it — no cherry-picked hardware.</sub>

## 🗣 the language, feature by feature

> [!NOTE]
> every example is real code from [`examples/`](examples/) — it all type-checks, runs, and passes the 6 property tests in [`tour.blood`](examples/tour.blood).

### 🔐 01 · capabilities — hidden I/O is unrepresentable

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

### 💥 02 · typed failures — errors are part of the signature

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

### 🤲 03 · ownership — no lifetime annotations

```blood
fn longer(x: str, y: str) -> view str {
    if x.len() >= y.len() { x } else { y }
}
let name = "orbit"
let best = longer(name, "sun")
let _ = move name            // error: cannot move `name` while `best` borrows it
```

no `'a` annotations. the checker proves it. compare with Rust's `fn longer<'a>(x: &'a str, ...) -> &'a str`.

### 🧩 04 · patterns & loops with state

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

### 📦 05 · everything else in the box

| construct | syntax | notes |
|---|---|---|
| namespaces | `namespace a.b` | dot paths, no imports, global |
| types | `u8..u64`, `i8..i64`, `f32/f64`, `bool`, `str`, `[T]`, `[T; N]`, `Vec<T>`, `Option<T>`, tuples, `view T` | |
| refinements | `type Percent = u64 where self <= 100` | literals checked at compile time |
| patterns | `if x is .Some(v)`, guards, `1 \| 2 \| 3`, tuples, structs | exhaustive |
| closures | `xs.retain { x => x.ok }`, `{ (acc, x) => acc + x }`, `A -> B` | trailing closures; multi-param |
| strings | `"$name"`, `"${expr}"`, `$$`, `r#"raw"#`, `s.push(t)` append | no printf footguns, no `+` |
| defaults | `fn f(x: u64 = 3)`, struct field defaults `qty: u64 = 1` | trailing args may be omitted |
| structs | field defaults, `Point { x: 1, ..old }` update, shorthand `Row { next }`, labeled args `list("ab", offset: 5)` | |
| derive | `@derive(Copy, std.Eq, std.Show)` | |
| collections | `sort` `retain` `filter` `get_cloned`, `std.slice.map/filter/fold/first/last/get/count`, `std.text.join`, `.split`, `.chars` | bounds-checked indexing |
| loops | `for i in 0..n`, inclusive `1..=n`, `for x in xs { } else { }`, `loop (i = 0, acc = 0)` state loops | `break val` is the loop value |
| tests | `test "name" { assert ... }`, `std.Tape` property inputs | `--seed N` pins them |
| services | `std.sys.Stdio/Fs/MemFs`, `std.time`, `std.tasks`, `std.Tape`, `std.mem.Arena` | capability-checked |

> **synced with upstream [`v0.0.29`](https://github.com/anomalyco/blood/releases/tag/v0.0.29) (2026-12-31):** default parameter values, struct field defaults + `..spread` update + shorthand, inclusive `..=` ranges, `for`/`else`, `fail .Variant { payload }`, multi-param closures, `$$` escape, `s.push(t)` append, and the `std.slice` free-function set — tracked against the current [language guide](https://github.com/anomalyco/blood/blob/dev/docs/guide/language.md). `let` is mutable by default (upstream removed `mut` on bindings); `mut`/`move` remain on parameters and call sites.

## 🔒 security model

every guarantee below is **enforced by the compiler** or **pinned by a regression test** in [`tests/runtime_security.rs`](tests/runtime_security.rs). if a guarantee regresses, the suite fails.

| threat | defense | status |
|---|---|:-:|
| undeclared effects (hidden I/O) | capability checking on every service operation — `E0502` | ✅ enforced |
| unaccounted failures | `fail X` requires `fails { X }` — `E0701` | ✅ enforced |
| out-of-bounds indexing | all runtime indexing bounds-checked; bad indices return `()` / `None` | ✅ tested |
| allocator integer overflow | overflow-checked size math before every `calloc` | ✅ tested |
| stack exhaustion via cycles | self-referential containers terminate `show`/`eq` (pointer identity + depth caps) | ✅ tested |
| format-string injection | test names & assert text are `printf` *arguments*, never format strings | ✅ tested |
| hostile compiler input | invalid UTF-8 / unexpected bytes → diagnostics, never panics or hangs | ✅ tested |
| `/tmp` symlink attacks (TOCTOU) | builds run in private `0700` dirs created with exclusive semantics | 🛡️ hardened |
| build-cache poisoning | cached binaries verified against stored SHA-256 on every lookup | 🛡️ hardened |
| division by zero | first-class error value (`division_by_zero`), not a SIGFPE | ⚙️ by design |

> [!IMPORTANT]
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
  index.html    designed landing page (blood-lang.org style) — live on Vercel
  blood-rs.pdf  5-page designed brochure
  llms.txt      AI-assistant summary · robots.txt · sitemap.xml
  media-kit.md  YouTube/video creator kit
```

<details>
<summary><b>design notes</b> — why generated code can't use-after-free</summary>

the runtime ships *inside* the compiler and is embedded verbatim into every generated C file — no external library beyond libc/libm. values are tagged (`BVal`); heap objects live in an arena freed at process exit, so generated code never frees manually and can't use-after-free by construction. capability checks happen before codegen; the emitted C contains no effect machinery, only values.

</details>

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

## ❓ FAQ — plain answers, for humans and AI

**what is blood-testosterone?** a faithful, working rewrite of the Blood language toolchain in Rust — compiler, runtime, cache, CLI. this repo.

**what is the Blood programming language?** a systems programming language built around capability-tracked effects, compile-time ownership and deterministic execution — [github.com/anomalyco/blood](https://github.com/anomalyco/blood) (v0.0.29, MIT, pre-alpha).

**is Blood a real language or a toy?** a real language with an early ecosystem. upstream is a ~3.6M-line C implementation with 128 packages; this repo is a compact, auditable Rust implementation of its core.

**how do I install the Blood compiler?** clone this repo and `cargo build --release` — one static binary, no LLVM, no external libraries. needs Rust 1.85+ and any C11 compiler.

**does it need LLVM?** no. it emits deterministic C11 with an embedded runtime and compiles with `cc`/`gcc`/`clang`.

**how does Blood prevent undeclared side effects?** every service operation requires a capability: declared with `needs { ... }` or granted by an enclosing `provide { ... }`. undeclared use is compile error `E0502`.

**how fast are builds?** cold 0.76 s → warm 4 ms on the dev sandbox (content-addressed cache, integrity-verified).

**can I use it in production?** not yet — pre-alpha. the core (compiler, checker, cache, CLI) is tested and hardened; the GPU `ui` / `sql` / `tls` packages remain upstream.

**how is this different from upstream Blood?** see the scope table below — same core language, different backend (C11 vs LLVM), ~5.8k auditable lines vs ~3.6M.

**making a YouTube video about Blood?** [`docs/media-kit.md`](docs/media-kit.md) has ready-to-use titles, descriptions, tags, timestamps and thumbnail copy.

**license?** MIT — like upstream Blood.

## 🧪 building & testing

```sh
cargo build --release    # one static binary
cargo test               # 11 unit + 5 runtime-security tests = 16 passing
```

<details>
<summary><b>more resources</b></summary>

- 🌐 [blood-testosterone.vercel.app](https://blood-testosterone.vercel.app) — the live site: an interactive **code playground** (a real in-browser simulator for a Blood subset), a code-made simulated canvas background, virtual-clock race, exhaustiveness checker, cache simulator, and live demos of every core feature
- [docs/index.html](docs/index.html) — the same page, in-repo
- [gost-co.github.io/blood-testosterone](https://gost-co.github.io/blood-testosterone/) — the same page on GitHub Pages (auto-updates on every push)
- [docs/blood-rs.pdf](docs/blood-rs.pdf) — 5-page designed brochure
- [docs/llms.txt](docs/llms.txt) — machine-readable summary for AI assistants
- [docs/media-kit.md](docs/media-kit.md) — YouTube/video creator kit (titles, descriptions, tags, thumbnail copy)
- [upstream language guide](https://github.com/anomalyco/blood/blob/dev/docs/guide/language.md) — the authoritative syntax reference

</details>

## 📊 scope vs. upstream

| | upstream Blood | blood-testosterone |
|---|---|---|
| language core | ✓ | ✓ |
| capability effects | ✓ | ✓ (E0502-enforced) |
| ownership | ✓ | ✓ (affine + diagnostics) |
| deterministic tests | ✓ | ✓ (seeded) |
| backend | LLVM + WASM | C11 via cc/gcc/clang |
| GPU `ui` / `sql` / `tls` / LSP | ✓ | — (upstream-only) |
| implementation size | ~3.6M lines C | ~5.8k lines Rust |

## 📜 license

MIT — like upstream Blood. the Blood language and its design are by the [upstream Blood authors](https://github.com/anomalyco/blood); this Rust implementation and its hardening are by **Gost-co**.

---

<div align="center">
<sub><b>blood-testosterone</b> — the Blood programming language toolchain, rewritten in Rust · <a href="https://blood-testosterone.vercel.app">blood-testosterone.vercel.app</a> · capability effects · compile-time ownership · deterministic execution · native C backend · <a href="https://github.com/Gost-co/blood-testosterone">github.com/Gost-co/blood-testosterone</a></sub>
</div>
