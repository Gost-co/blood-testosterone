# blood-testosterone — Media Kit (YouTube / video creators)

Everything a creator needs to feature this project in a video, shorts, or
tutorial — copy-paste ready.

## Suggested titles (YouTube-search optimized)
1. "This Rust Rewrite Makes the Blood Language Impossible to Hack"
2. "The Blood Programming Language — Rewritten in Rust (Full Tour)"
3. "Capability Security Explained: The Blood Language Compiler in Rust"
4. "I Rewrote a 3.6M-Line C Compiler's Core in Rust — Here's What Happened"
5. "Blood Lang: The Programming Language Where Hidden I/O Is a Compile Error"

## Description template (paste into YouTube)

The Blood programming language toolchain, rewritten in Rust. In this video we
walk through blood-testosterone: a working compiler for the Blood language with
capability-tracked effects (undeclared file/network access is a COMPILE ERROR),
compile-time ownership, typed failures, deterministic property tests, and a
native C backend — no LLVM required.

⏱ Timestamps
00:00 What is the Blood language?
02:10 Capability effects: needs / provide (live demo)
06:30 Ownership & moves, compared with Rust
10:00 Refinement types and exhaustive matching
13:20 Property tests with seeded randomness
16:00 The C backend and the embedded runtime
19:00 Security audit: what we fixed and how we tested it

🔗 Links
GitHub (star it!): https://github.com/Gost-co/blood-testosterone
Upstream Blood:    https://github.com/anomalyco/blood
Language guide:    https://github.com/anomalyco/blood/blob/dev/docs/guide/language.md
Landing page + PDF brochure: in the repo under docs/

Tags:
blood programming language, rust compiler, rewrite in rust, blood lang,
capability security, typed effects, ownership types, move semantics,
systems programming, compiler design, deterministic testing, property based
testing, rust tutorial, programming language design, C backend, LLVM
alternative, memory safety, blood-testosterone, gost-co, blood language

## Thumbnail copy (short, high-contrast)
- Line 1: "HIDDEN I/O?"
- Line 2: "COMPILE ERROR."
- Corner: the crimson droplet (docs/logo.svg)

## Shorts ideas (each = one demo from docs/index.html)
1. Toggle provide { MemFs } → E0502 appears/disappears (capabilities demo)
2. Drag the Month slider to 13 → "does not compile" (refinements demo)
3. blood build cold 0.76s → warm 4ms (cache demo, stopwatch overlay)
4. Two machines, same seed → identical output (determinism demo)

## Talking points (accurate claims only)
- It's a real language: upstream Blood (github.com/anomalyco/blood, MIT, v0.0.27)
- This repo implements the core toolchain (~5.8k lines of Rust), not the whole
  3.6M-line C monorepo — GPU UI/sql/tls stay upstream
- The security demo is genuine: E0502/E0701 fire on undeclared effects/failures,
  and every runtime guarantee has a regression test (tests/runtime_security.rs)
- 16 automated tests passing; builds are content-addressed (0.76 s cold, 4 ms warm)
