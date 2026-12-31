#!/usr/bin/env python3
"""Build docs/blood-rs.pdf — a designed, dark-theme brochure for blood-testosterone."""
import math
import re
from reportlab.lib.pagesizes import A4
from reportlab.lib.colors import HexColor
from reportlab.pdfgen import canvas
from reportlab.pdfbase import pdfmetrics
from reportlab.pdfbase.ttfonts import TTFont
from reportlab.lib.utils import simpleSplit

W, H = A4
BG      = HexColor("#0d0f12")
PANEL   = HexColor("#12151a")
CARD    = HexColor("#161a21")
LINE    = HexColor("#232933")
TEXT    = HexColor("#e8e6e3")
DIM     = HexColor("#9aa3af")
FAINT   = HexColor("#6b7280")
RED     = HexColor("#ff4d5e")
RED2    = HexColor("#c21f2f")
GREEN   = HexColor("#3ecf8e")
AMBER   = HexColor("#f5a623")
BLUE    = HexColor("#6aa6ff")
PURPLE  = HexColor("#d2a8ff")
ORANGE  = HexColor("#ffab70")
GRAYC   = HexColor("#5b6472")
CODEBG  = HexColor("#0a0c0f")
CODETXT = HexColor("#c9d1d9")

FD = "/usr/share/fonts/truetype/dejavu/"
pdfmetrics.registerFont(TTFont("DVS",   FD + "DejaVuSans.ttf"))
pdfmetrics.registerFont(TTFont("DVS-B", FD + "DejaVuSans-Bold.ttf"))
pdfmetrics.registerFont(TTFont("DVM",   FD + "DejaVuSansMono.ttf"))
pdfmetrics.registerFont(TTFont("DVM-B", FD + "DejaVuSansMono-Bold.ttf"))
pdfmetrics.registerFont(TTFont("DVM-O", FD + "DejaVuSansMono-Oblique.ttf"))

c = canvas.Canvas("/home/user/blood-rs/docs/blood-rs.pdf", pagesize=A4)
c.setTitle("blood-testosterone — the Blood toolchain, rewritten in Rust")
c.setAuthor("Gost-co")
c.setSubject("Blood programming language · Rust rewrite · capability-tracked effects · compile-time ownership · deterministic execution")
c.setKeywords("Blood, blood-lang, Rust, compiler, programming language, effects systems, "
              "capability security, ownership, affine types, deterministic testing, property testing, "
              "C backend, LLVM alternative, blood-testosterone, Gost-co")

M = 46
MAXW = W - 2 * M

def droplet(cx, cy, s):
    p = c.beginPath()
    n = 84
    for i in range(n + 1):
        t = 2 * math.pi * i / n
        x = math.sin(t) * (math.sin(t / 2) ** 3) * s
        y = -math.cos(t) * s
        (p.moveTo if i == 0 else p.lineTo)(cx + x, cy + y)
    p.close()
    c.drawPath(p, fill=1, stroke=0)

def bg_page():
    c.setFillColor(BG)
    c.rect(0, 0, W, H, fill=1, stroke=0)

def glow(cx, cy, r, color):
    for i in range(20, 0, -1):
        c.setFillColor(color, alpha=0.011 * (1 - i / 20) + 0.005)
        c.circle(cx, cy, r * i / 20, fill=1, stroke=0)

def kicker(text, y):
    c.setFont("DVM-B", 9.5)
    c.setFillColor(RED)
    c.drawString(M, y, text.upper())

def h2(text, y, maxw=MAXW, size=26):
    while pdfmetrics.stringWidth(text, "DVS-B", size) > maxw and size > 12:
        size -= 1
    c.setFont("DVS-B", size)
    c.setFillColor(TEXT)
    c.drawString(M, y, text)
    return size

def sub(text, y, maxw=MAXW - 10, size=10.5, color=DIM):
    c.setFont("DVS", size)
    c.setFillColor(color)
    for line in simpleSplit(text, "DVS", size, maxw):
        c.drawString(M, y, line)
        y -= size * 1.5
    return y

def footer(page):
    c.setFont("DVM", 8)
    c.setFillColor(FAINT)
    c.drawString(M, 26, "blood-testosterone · github.com/Gost-co/blood-testosterone · MIT")
    c.drawRightString(W - M, 26, f"{page:02d}")

KEYWORDS = {"pub","fn","let","if","else","match","loop","break","continue","fail","needs","fails",
            "provide","catch","assert","test","struct","enum","type","derive","mut","move","for",
            "in","return","namespace","where","is","view","linear","as","true","false","use"}
TYPES = {"u8","u16","u32","u64","i8","i16","i32","i64","f32","f64","bool","str","Vec","Option",
         "Point","Shape","Temp","Scale","OutOfRange","MaybeInt","TooBig","Missing","Month","Tape",
         "IoError","MemFs","Stdio","Fs","Clock","Range","String"}
FNS = {"write_out","write_line","read_text","retain","filter","sort","pick","join","show","split",
       "len","push","get_cloned","from_fahrenheit","show_temp","report","area","sum_to","evens",
       "risky","lenient","rescued","main","greet","quarter","check","describe","shift","bump",
       "classify","picky","first_or_zero","mem_scratch","new","is_sorted","draw","fetch"}

def code_block(x, y_top, w, lines, title=None, fs=8.4, lh=11.8):
    n = len(lines)
    head = 24 if title else 0
    h = head + 14 + n * lh + 6
    c.setFillColor(CODEBG)
    c.roundRect(x, y_top - h, w, h, 10, fill=1, stroke=0)
    c.setStrokeColor(LINE); c.setLineWidth(1)
    c.roundRect(x, y_top - h, w, h, 10, fill=0, stroke=1)
    if title:
        c.setFont("DVM", 8); c.setFillColor(FAINT)
        c.drawString(x + 14, y_top - 16, title)
        c.setFillColor(RED)
        c.circle(x + w - 18, y_top - 15, 3.2, fill=1, stroke=0)
    yy = y_top - head - 17
    pat = re.compile(r'(//[^\n]*)|("(?:[^"\\]|\\.)*")|(\b\d+(?:\.\d+)?\b)|([A-Za-z_][A-Za-z0-9_]*)')
    for ln in lines:
        xx = x + 14
        pos = 0
        for m in pat.finditer(ln):
            if m.start() > pos:
                c.setFont("DVM", fs); c.setFillColor(CODETXT)
                c.drawString(xx, yy, ln[pos:m.start()])
                xx += c.stringWidth(ln[pos:m.start()], "DVM", fs)
            tok = m.group(0)
            if m.group(1): col, f = GRAYC, "DVM-O"
            elif m.group(2): col, f = GREEN, "DVM"
            elif m.group(3): col, f = ORANGE, "DVM"
            elif tok in KEYWORDS: col, f = RED, "DVM-B"
            elif tok in TYPES: col, f = BLUE, "DVM"
            elif tok in FNS: col, f = AMBER, "DVM"
            elif tok[0].isupper(): col, f = PURPLE, "DVM"
            else: col, f = CODETXT, "DVM"
            c.setFont(f, fs); c.setFillColor(col)
            c.drawString(xx, yy, tok)
            xx += c.stringWidth(tok, f, fs)
            pos = m.end()
        if pos < len(ln):
            c.setFont("DVM", fs); c.setFillColor(CODETXT)
            c.drawString(xx, yy, ln[pos:])
        yy -= lh
    return y_top - h

def term_block(x, y_top, w, rows, title="terminal", fs=9.2, lh=17):
    h = 26 + 12 + len(rows) * lh + 8
    c.setFillColor(CODEBG)
    c.roundRect(x, y_top - h, w, h, 10, fill=1, stroke=0)
    c.setStrokeColor(LINE); c.roundRect(x, y_top - h, w, h, 10, fill=0, stroke=1)
    c.setFillColor(CARD); c.roundRect(x, y_top - 26, w, 26, 10, fill=1, stroke=0)
    c.rect(x, y_top - 26, w, 13, fill=1, stroke=0)
    for i, col in enumerate([HexColor("#ff5f57"), HexColor("#febc2e"), HexColor("#28c840")]):
        c.setFillColor(col); c.circle(x + 15 + i * 15, y_top - 13, 4.2, fill=1, stroke=0)
    c.setFont("DVM", 7.6); c.setFillColor(FAINT)
    c.drawString(x + 62, y_top - 16, title)
    yy = y_top - 44
    for pr, cmd, out, outcol in rows:
        xx = x + 15
        c.setFont("DVM-B", fs); c.setFillColor(RED)
        c.drawString(xx, yy, pr); xx += c.stringWidth(pr, "DVM-B", fs)
        c.setFont("DVM", fs); c.setFillColor(TEXT)
        c.drawString(xx, yy, cmd); xx += c.stringWidth(cmd, "DVM", fs)
        if out:
            c.setFont("DVM", fs); c.setFillColor(outcol)
            c.drawString(xx + 8, yy, out)
        yy -= lh
    return y_top - h

def chip(x, y, label, color):
    c.setFont("DVM-B", 8)
    tw = c.stringWidth(label, "DVM-B", 8)
    c.setFillColor(color, alpha=0.10)
    c.roundRect(x, y - 5, tw + 18, 16, 8, fill=1, stroke=0)
    c.setStrokeColor(color, alpha=0.45); c.setLineWidth(0.8)
    c.roundRect(x, y - 5, tw + 18, 16, 8, fill=0, stroke=1)
    c.setFillColor(color)
    c.drawString(x + 9, y, label)
    return tw + 18

def feature_card(x, y, w, h, icon, title, body):
    c.setFillColor(CARD)
    c.roundRect(x, y - h, w, h, 10, fill=1, stroke=0)
    c.setStrokeColor(LINE); c.setLineWidth(1)
    c.roundRect(x, y - h, w, h, 10, fill=0, stroke=1)
    c.setFillColor(RED, alpha=0.12)
    c.roundRect(x + 12, y - 36, 22, 22, 7, fill=1, stroke=0)
    c.setFont("DVM-B", 10); c.setFillColor(RED)
    c.drawCentredString(x + 23, y - 29.5, icon)
    tsz = 10.5
    while pdfmetrics.stringWidth(title, "DVS-B", tsz) > w - 58 and tsz > 8:
        tsz -= 0.5
    c.setFont("DVS-B", tsz); c.setFillColor(TEXT)
    c.drawString(x + 42, y - 27.5, title)
    c.setFont("DVS", 8.4); c.setFillColor(DIM)
    yy = y - 44
    for line in simpleSplit(body, "DVS", 8.4, w - 24):
        c.drawString(x + 12, yy, line)
        yy -= 11.6

# ================================================================= PAGE 1 · COVER
bg_page()
glow(W * 0.6, H * 0.86, 330, RED)
glow(W * 0.16, H * 0.16, 260, BLUE)

droplet(M + 30, H - 88, 26)
c.setFont("DVM-B", 11.5); c.setFillColor(TEXT)
c.drawString(M + 64, H - 92, "blood-testosterone")
c.setFont("DVM", 9); c.setFillColor(FAINT)
c.drawString(M + 64, H - 106, "v0.1.0 · MIT · rust 1.85+")

c.setFont("DVS-B", 44)
c.setFillColor(TEXT)
c.drawString(M, H - 168, "The Blood toolchain,")
c.setFillColor(RED)
c.drawString(M, H - 218, "rewritten in Rust.")

c.setFont("DVS", 12); c.setFillColor(DIM)
for i, line in enumerate([
    "Capability-tracked effects. Compile-time ownership. Deterministic execution.",
    "A faithful, working compiler for the Blood programming language —",
    "one static Rust binary with an embedded C runtime. Zero dependencies.",
]):
    c.drawString(M, H - 250 - i * 19, line)

xx = M
for label, col in [("capability effects", RED), ("ownership", BLUE), ("deterministic", GREEN),
                   ("C11 backend", AMBER), ("16 tests passing", GREEN), ("MIT", PURPLE)]:
    xx += chip(xx, H - 330, label, col) + 8

half = (MAXW - 14) / 2
term_block(M, H - 360, half, [
    ("$ ", "blood new hello && cd hello", "", TEXT),
    ("$ ", "blood check", "./main.blood: ok", GREEN),
    ("$ ", "blood test", "ok greets · 1 passed", GREEN),
    ("$ ", "blood run", "hello, world", TEXT),
    ("$ ", "cargo build --release", "one static binary", DIM),
], title="quick start")

code_block(M + half + 14, H - 360, half, [
    "pub fn main() needs { std.sys.Stdio }",
    "             fails { std.sys.IoError } {",
    '    std.sys.Stdio.write_out("hi\\n")?',
    "}",
    "",
    "pub fn sum_to(n: u64) -> u64 {",
    "    loop (i: u64 = 0, acc: u64 = 0) {",
    "        if i >= n { break acc }",
    "        continue(i + 1, acc + i)",
    "    }",
    "}",
], title="hello.blood — the language on one screen", fs=8.2, lh=13.4)

c.setFont("DVS", 9.5); c.setFillColor(FAINT)
c.drawString(M, 44 + 22, "Every feature is enforced by the compiler and pinned by regression tests — see the security model inside.")

footer(1)
c.showPage()

# ================================================================= PAGE 2 · LANGUAGE
bg_page()
glow(W * 0.85, H * 0.92, 270, RED)
kicker("01 · the language", H - 56)
h2("Effects you declare. Errors you account for.", H - 86)
y = sub("Services are capabilities: a function lists what it needs, tests substitute fake services with provide. "
        "Failures are part of every signature. Ownership is checked before codegen runs.", H - 108)

half = (MAXW - 14) / 2
y1 = code_block(M, y - 12, half, [
    "// capabilities are part of the signature",
    "pub fn main() needs { std.sys.Stdio }",
    "             fails { std.sys.IoError } {",
    '    std.sys.Stdio.write_out("hi\\n")?',
    "}",
    "",
    "// failures must be declared to be raised",
    "pub fn risky(n: u64) fails OutOfRange {",
    "    if n > 1000 { fail OutOfRange }",
    "    n",
    "}",
    "",
    "// `??` defaults, `catch` rescues",
    "pub fn lenient(n: u64) -> u64 {",
    "    risky(n) ?? 0",
    "}",
], title="effects.blood")
code_block(M + half + 14, y - 12, half, [
    "// exhaustive match — no default needed",
    "pub fn area(s: Shape) -> i64 {",
    "    match s {",
    "        .Rect { w, h } => w * h,",
    "        .Circle(r) => 3 * r * r,",
    "        .Empty => 0,",
    "    }",
    "}",
    "",
    "// loops carry state; break carries value",
    "pub fn sum_to(n: u64) -> u64 {",
    "    loop (i: u64 = 0, acc: u64 = 0) {",
    "        if i >= n { break acc }",
    "        continue(i + 1, acc + i)",
    "    }",
    "}",
], title="match.blood")

kicker("02 · core features", y1 - 26)
h2("The language, feature by feature", y1 - 54)
y = y1 - 74
cw = (MAXW - 12) / 2
cards = [
    ("→", "Affine ownership", "Values move by default; mut / move at call sites; @derive(Copy) for the rest. Use-after-move is caught statically."),
    ("◈", "Pattern matching", "Exhaustive match over enums, if x is .Some(v), guards, or-patterns, tuple and struct patterns."),
    ("λ", "Closures", "Trailing-closure pipelines: xs.retain { x => x.ok }. Function types A -> B; captures checked."),
    ("❝", "Strings", "Interpolation \"$name\" and \"${expr}\", raw strings r#\"...\"#, $$ escapes. No printf footguns."),
    ("⌘", "Refinement types", "type Percent = u64 where self <= 100 — literals checked at compile time, .check() at runtime."),
    ("▣", "Collections", "Vec<T>, [T], [T; N]; sort / retain / filter / get_cloned; std.text.join; bounds-checked indexing."),
]
for i, (icon, t, b) in enumerate(cards):
    feature_card(M + (i % 2) * (cw + 12), y - (i // 2) * 76, cw, 68, icon, t, b)
footer(2)
c.showPage()

# ================================================================= PAGE 3 · SECURITY + DETERMINISM
bg_page()
glow(W * 0.2, H * 0.88, 280, RED)
kicker("03 · security model", H - 56)
h2("Audited before shipping", H - 86)
y = sub("Every guarantee is enforced by the compiler or pinned by an automated regression test in "
        "tests/runtime_security.rs. If a guarantee regresses, the test suite fails.", H - 108)

rows = [
    ("Undeclared effects (hidden I/O)", "capability check on every service op", "E0502", "enforced"),
    ("Unaccounted failures", "fail X requires fails { X }", "E0701", "enforced"),
    ("Out-of-bounds indexing", "bounds-checked; bad index → () / None", "runtime", "tested"),
    ("Allocator integer overflow", "checked size math before calloc", "b_size_*_ok", "tested"),
    ("Stack exhaustion via cycles", "pointer identity + depth caps in show/eq", "depth caps", "tested"),
    ("Format-string injection", "names are printf args, never formats", "regression", "tested"),
    ("Hostile compiler input", "diagnostics, never panics or hangs", "lexer", "tested"),
    ("/tmp symlink attacks (TOCTOU)", "private 0700 dirs, exclusive create", "driver", "hardened"),
    ("Build-cache poisoning", "SHA-256 verified on every lookup", "cache", "hardened"),
    ("Division by zero", "first-class error value, no SIGFPE", "runtime", "by design"),
]
ty = y - 8
c.setFillColor(PANEL); c.roundRect(M, ty - len(rows) * 23 - 36, MAXW, len(rows) * 23 + 36, 12, fill=1, stroke=0)
c.setFont("DVM-B", 7.6); c.setFillColor(FAINT)
c.drawString(M + 14, ty - 8, "THREAT"); c.drawString(M + 220, ty - 8, "DEFENSE")
c.drawString(W - M - 148, ty - 8, "MECHANISM"); c.drawRightString(W - M - 12, ty - 8, "STATUS")
yy = ty - 32
for threat, defense, mech, status in rows:
    c.setFont("DVS-B", 8.8); c.setFillColor(TEXT)
    c.drawString(M + 14, yy, threat)
    c.setFont("DVS", 8.2); c.setFillColor(DIM)
    dlines = simpleSplit(defense, "DVS", 8.2, (W - M - 148) - (M + 220) - 14)
    c.drawString(M + 220, yy, dlines[0] if dlines else "")
    c.setFont("DVM", 7.8); c.setFillColor(BLUE)
    c.drawString(W - M - 148, yy, mech)
    col = GREEN if status != "by design" else AMBER
    c.setFont("DVM-B", 8); c.setFillColor(col)
    c.drawRightString(W - M - 12, yy, "✓ " + status)
    yy -= 23
y = yy - 22
c.setFont("DVM-O", 8.6); c.setFillColor(FAINT)
for line in simpleSplit("Threat model: compile-time checks make undeclared effects unrepresentable; they do not sandbox code that "
                        "legitimately holds std.sys.Fs — that capability grants real filesystem access, as upstream documents.",
                        "DVM-O", 8.6, MAXW):
    c.drawString(M, y, line); y -= 13

y -= 14
kicker("04 · determinism", y)
h2("Same source, same world, every time", y - 28, size=24)
y = sub("Time is virtual, randomness is a seeded xorshift, and race() picks the task with the smaller simulated clock. "
        "Property tests are reproducible with --seed.", y - 46)
half = (MAXW - 14) / 2
code_block(M, y - 8, half, [
    "// randomized inputs, pinned by seed",
    'test "sorts any vector" (t: std.Tape) {',
    "    let n = t.pick(100)",
    "    let xs = std.slice.new(n, 0)",
    "    xs.sort()",
    "    assert xs.is_sorted()",
    "}",
], title="prop.blood")
term_block(M + half + 14, y - 8, half, [
    ("$ ", "blood test --seed 42", "ok sorts any vector", GREEN),
    ("$ ", "blood test --seed 42", "identical, byte for byte", DIM),
], title="reproducible")
footer(3)
c.showPage()

# ================================================================= PAGE 4 · FEATURE SURFACE + CLI
bg_page()
glow(W * 0.82, H * 0.9, 260, BLUE)
kicker("05 · everything implemented", H - 56)
h2("The full feature surface", H - 86)
y = sub("What ships in this repository today — each item working, tested, and documented with examples.", H - 108)

cw = (MAXW - 2 * 12) / 3
cards = [
    ("◆", "Capability effects", "needs / provide / E0502 enforcement; MemFs + deterministic clock substitutes."),
    ("⊘", "Typed failures", "fail / fails / E0701; ? propagate; ?? default; catch arms with payloads."),
    ("→", "Ownership", "Affine moves, mut / move modes, @derive(Copy), use-after-move diagnostics."),
    ("◈", "Patterns", "Exhaustive match, if is, guards, or-patterns, tuples, struct patterns."),
    ("↻", "Loops with state", "loop (i: u64 = 0) { continue(..) / break val } with old-state semantics."),
    ("λ", "Closures", "Trailing-closure calls, captures by value, fn types A -> B."),
    ("❝", "Strings", "$name + ${expr} interpolation, raw strings, split / trim / join / chars."),
    ("⌘", "Refinements", "type T = u64 where self <= 100; runtime .check() validation."),
    ("▣", "Collections", "Vec<T> ops, ranges, indexing, std.slice.new, std.text.join/show."),
    ("✦", "Property tests", "test blocks, std.Tape random inputs, --seed pinning, assert with source excerpt."),
    ("⟳", "Incremental cache", "SHA-256 content-addressed artifacts with integrity verification."),
    ("⬢", "Native backend", "Deterministic C11 + embedded single-header runtime; cc / gcc / clang."),
]
ch = 88
for i, (icon, t, b) in enumerate(cards):
    feature_card(M + (i % 3) * (cw + 12), y - (i // 3) * (ch + 10), cw, ch, icon, t, b)
y = y - 4 * (ch + 10) - 4

kicker("06 · cli", y)
h2("One binary, five verbs", y - 26)
y = y - 44
verbs = [
    ("blood new <name>", "scaffold blood.toml + main.blood + README"),
    ("blood check [file]", "parse + type / capability / ownership check"),
    ("blood build [file]", "cached native build; -o copies, --emit-c dumps C"),
    ("blood run [file] [-- args]", "build (usually cached) and run"),
    ("blood test [file] [--seed]", "run every test block; --seed pins property tests"),
    ("blood cache clear", "drop cached artifacts"),
]
for verb, desc in verbs:
    c.setFont("DVM-B", 9.6); c.setFillColor(RED)
    c.drawString(M, y, "$ " + verb)
    c.setFont("DVS", 9); c.setFillColor(DIM)
    c.drawString(M + 262, y, desc)
    y -= 19.5
footer(4)
c.showPage()

# ================================================================= PAGE 5 · ARCHITECTURE + QUICK START
bg_page()
glow(W * 0.16, H * 0.9, 260, RED)
kicker("07 · architecture", H - 56)
h2("From source to silicon, in five stages", H - 86)
stages = [
    ("lexer.rs", "Lex", "spans, lines, interpolation, raw strings"),
    ("parser.rs", "Parse", "patterns, closures, loops with state"),
    ("check.rs", "Check", "types · capabilities · ownership · exhaustiveness"),
    ("codegen.rs", "Codegen", "deterministic C11 + embedded runtime"),
    ("driver.rs", "Build", "private temp dirs, cc, SHA-256 cache"),
]
sw = (MAXW - 4 * 12) / 5
xx = M
yy = H - 118
for tag, name, desc in stages:
    c.setFillColor(CARD); c.roundRect(xx, yy - 84, sw, 84, 10, fill=1, stroke=0)
    c.setStrokeColor(LINE); c.roundRect(xx, yy - 84, sw, 84, 10, fill=0, stroke=1)
    c.setFont("DVM", 7.4); c.setFillColor(RED); c.drawString(xx + 12, yy - 17, tag)
    c.setFont("DVS-B", 11.5); c.setFillColor(TEXT); c.drawString(xx + 12, yy - 38, name)
    c.setFont("DVS", 7.2); c.setFillColor(DIM)
    for i, line in enumerate(simpleSplit(desc, "DVS", 7.2, sw - 22)[:3]):
        c.drawString(xx + 12, yy - 53 - i * 9.6, line)
    xx += sw + 12

y = H - 232
kicker("08 · quick start", y)
h2("Sixty seconds to hello, world", y - 26)
half = (MAXW - 14) / 2
code_block(M, y - 44, half, [
    "$ cargo build --release",
    "$ blood new hello && cd hello",
    "$ blood check",
    "./main.blood: ok",
    "$ blood test",
    "ok greets",
    "1 passed, 0 failed",
    "$ blood run",
    "hello, world",
], title="quick start", fs=9)
code_block(M + half + 14, y - 44, half, [
    "namespace hello",
    "",
    "pub fn greet(name: str) -> str {",
    '    "hello, $name"',
    "}",
    "",
    "pub fn main() needs { std.sys.Stdio }",
    "             fails { std.sys.IoError } {",
    '    std.sys.Stdio.write_out(',
    '        "${greet("world")}\\n")?',
    "}",
    "",
    'test "greets" {',
    '    assert greet("blood") == "hello, blood"',
    "}",
], title="main.blood — generated by blood new", fs=8.0, lh=11.4)

y = y - 44 - 14 - 15 * 11.4 - 30
kicker("09 · links", y)
h2("Find it anywhere", y - 26)
links = [
    ("Repository", "github.com/Gost-co/blood-testosterone"),
    ("Landing page", "docs/index.html in this repository"),
    ("Examples", "examples/hello.blood · tour.blood · units.blood"),
    ("Security tests", "tests/runtime_security.rs"),
    ("Language reference", "github.com/anomalyco/blood — docs/guide"),
]
yy = y - 48
for k, v in links:
    c.setFont("DVS-B", 9.2); c.setFillColor(TEXT); c.drawString(M, yy, k)
    c.setFont("DVM", 8.8); c.setFillColor(BLUE); c.drawString(M + 190, yy, v)
    yy -= 18
footer(5)
c.showPage()

c.save()
print("PDF written: docs/blood-rs.pdf")
