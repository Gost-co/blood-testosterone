# Changelog

All notable changes to blood-testosterone are documented here.
Format follows [Keep a Changelog](https://keepachangelog.com) — versions follow
the crate version (semver); tags may be written with padded minors (v0.01.0).

## [0.1.0] — tag `v0.01.0` — 2026-12-31

First tagged release. The core toolchain, audited and hardened.

### Added
- **Compiler pipeline** — lexer, recursive-descent + precedence-climbing parser,
  AST, semantic checker, C codegen, driver — all in Rust (~5,800 lines).
- **Capability-tracked effects** — `needs` / `provide` enforced by the checker;
  undeclared service use is compile error `E0502`.
- **Typed failures** — `fail` / `fails`; undeclared `fail` is compile error
  `E0701`; `?` propagate, `??` default, `catch` arms with payloads.
- **Affine ownership** — moves, `mut` / `move` call-site modes, `@derive(Copy)`,
  use-after-move diagnostics; view borrows without lifetime annotations.
- **Patterns** — exhaustive `match` over enum variants, `if x is .Some(v)`,
  guards, or-patterns, tuple and struct patterns.
- **Loops with state** — `loop (i: u64 = 0, acc: u64 = 0)` with
  `continue(a, b)` old-state semantics and `break val` as the loop value.
- **Closures** — trailing-closure method calls (`xs.retain { x => .. }`),
  captures checked and passed via the closure environment.
- **Refinement types** — `type Percent = u64 where self <= 100`.
- **Strings** — `$name` / `${expr}` interpolation, raw strings, split/trim/join.
- **Property tests** — `test` blocks, seeded `std.Tape` inputs, `--seed N`
  pinning; deterministic clock, RNG and `race` scheduling.
- **Native backend** — deterministic C11 emission with the embedded
  single-header runtime `runtime/blood_rt.h`; compiled by `cc`/`gcc`/`clang`.
  No LLVM required. libc + libm are the only dependencies.
- **Build cache** — SHA-256 content-addressed artifacts with integrity
  verification on every lookup (cold 0.76 s → warm 4 ms on the dev sandbox).
- **CLI** — `blood new`, `check`, `build` (`-o`, `--emit-c`), `run` (`--`),
  `test` (`--seed`), `cache clear`.
- **Examples** — `hello.blood`, `tour.blood` (6 tests), `units.blood`.
- **Tests** — 16 passing: 11 unit tests + 5 compiled C security harnesses
  (`tests/runtime_security.rs`).

### Security (audited before shipping)
- Overflow-checked allocation size math before every `calloc`; oversized
  requests fail with an error value instead of truncating heap blocks.
- Bounds-checked indexing everywhere; negative/huge indices return `()`/`None`.
- `show`/`eq` terminate on self-referential containers (pointer identity +
  depth caps) — `xs.push(xs)` cannot smash the stack.
- Test names and assert text are emitted as `printf` arguments, never as
  format strings (injection regression-tested).
- Invalid UTF-8 and unexpected bytes yield diagnostics — no panics, no hangs.
- Builds run in private `0700` temp directories created with exclusive
  semantics (TOCTOU-safe); cached binaries SHA-256-verified on lookup
  (cache-poisoning-safe); `new_project` validates names strictly.

### Documentation
- Designed landing page `docs/index.html` in the blood-lang.org style with
  live demos, JSON-LD, OpenGraph cards and an AI-readable summary block.
- 5-page PDF brochure `docs/blood-rs.pdf`; social card `docs/card.png`.
- SEO/AI discovery: `docs/llms.txt`, `robots.txt`, `sitemap.xml`.
- `docs/media-kit.md` for video creators.

### Not in this release (upstream-only)
GPU `ui` library, `sql`/`bsqlite`, `tls`/`crypto` packages, LSP server,
package catalog, LLVM/WASM backend.

[0.1.0]: https://github.com/Gost-co/blood-testosterone/releases/tag/v0.01.0
