//! Security regression tests for the native runtime.
//!
//! Each test compiles a small C harness against the embedded runtime and
//! asserts that hostile or malformed inputs fail *closed* — with an error
//! value or a truncated display — never with out-of-bounds memory access,
//! unbounded recursion, or format-string interpretation.

use blood_rs::runtime::RUNTIME_C;
use std::process::Command;

fn build_and_run(main_body: &str) -> (bool, String) {
    build_and_run_named("harness", main_body)
}

fn build_and_run_named(name: &str, main_body: &str) -> (bool, String) {
    let src = format!(
        "{runtime}\nint main(void) {{\n    b_init();\n    b_register_variant(\"None\", 0, 0);\n    b_register_variant(\"Some\", 1, 1);\n    b_register_variant(\"Ok\", 0, 1);\n    b_register_variant(\"Err\", 1, 1);\n{body}\n}}\n",
        runtime = RUNTIME_C,
        body = main_body
    );
    let dir = std::env::temp_dir().join(format!(
        "blood-rt-sec-{}-{}-{}",
        name,
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0)
    ));
    let _ = std::fs::create_dir_all(&dir);
    let c_path = dir.join(format!("{}.c", name));
    let exe = dir.join(name);
    std::fs::write(&c_path, &src).expect("write harness");

    let out = Command::new("cc")
        .arg("-std=gnu11")
        .arg("-O1")
        .arg("-lm")
        .arg("-o")
        .arg(&exe)
        .arg(&c_path)
        .output()
        .expect("invoke cc");
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).to_string();
        let _ = std::fs::remove_dir_all(&dir);
        panic!("runtime harness failed to compile:\n{}", stderr);
    }
    let run = Command::new(&exe).output().expect("run harness");
    let stdout = String::from_utf8_lossy(&run.stdout).to_string();
    let ok = run.status.success();
    let _ = std::fs::remove_dir_all(&dir);
    (ok, stdout)
}

#[test]
fn runtime_rejects_oversized_vec_fill() {
    let (ok, out) = build_and_run_named("oversize", r#"    // A size that would overflow size_t when scaled by sizeof(BVal).
    BVal v = b_vec_filled(b_int((int64_t)1 << 62), b_int(1));
    if (b_has_error) {
        printf("rejected\n");
    } else {
        printf("len=%lld\n", (long long)b_len(v).as.i);
    }
    return b_has_error ? 0 : 1;
"#,
    );
    assert!(ok, "process should exit cleanly, out: {out}");
    assert!(out.contains("rejected"), "oversized fill must set an error, out: {out}");
}

#[test]
fn runtime_bounds_check_indexing() {
    let (ok, out) = build_and_run_named("bounds", r#"    BVal xs = b_vec_filled(b_int(3), b_int(7));
    BVal oob = b_index(xs, b_int(1000000));
    BVal neg = b_index(xs, b_int(-5));
    BVal oob_get = b_vec_get_cloned(xs, b_int(42));
    BVal ok_get = b_vec_get_cloned(xs, b_int(1));
    if (oob.kind == BV_UNIT && neg.kind == BV_UNIT
        && b_option_is_none(oob_get).as.b && b_option_is_some(ok_get).as.b) {
        printf("bounds-ok\n");
    }
    b_set_index(xs, b_int(-1), b_int(0));
    b_set_index(xs, b_int(999999), b_int(0));
    printf("no-crash\n");
    return 0;
"#,
    );
    assert!(ok, "out: {out}");
    assert!(out.contains("bounds-ok") && out.contains("no-crash"), "out: {out}");
}

#[test]
fn runtime_show_survives_self_referential_vec() {
    let (ok, out) = build_and_run_named("cycle", r#"    // xs contains itself: a naive recursive printer would smash the stack.
    BVal xs = b_vec_empty();
    b_vec_push(xs, xs);
    BVal shown = b_show(xs);
    if (shown.kind != BV_STR) return 2;
    BVal eq = b_bool(b_eq(xs, xs));
    if (eq.as.b) printf("cycle-ok\n");
    return 0;
"#,
    );
    assert!(ok, "self-referential show/eq must terminate, out: {out}");
    assert!(out.contains("cycle-ok"), "out: {out}");
}

#[test]
fn runtime_parse_u64_rejects_overflow() {
    let (ok, out) = build_and_run_named("parse", r#"    BVal r = b_parse_u64(b_str("99999999999999999999999999"));
    if (r.kind == BV_ENUM && strcmp(b_variant_name(r), "Err") == 0) {
        printf("range-ok\n");
    }
    BVal ok = b_parse_u64(b_str("42"));
    if (ok.kind == BV_ENUM && strcmp(b_variant_name(ok), "Ok") == 0) {
        printf("parse-ok\n");
    }
    return 0;
"#,
    );
    assert!(ok, "out: {out}");
    assert!(out.contains("range-ok") && out.contains("parse-ok"), "out: {out}");
}

#[test]
fn runtime_tape_pick_zero_safe() {
    let (ok, out) = build_and_run_named("pick", r#"    BVal z = b_tape_pick(b_int(0));
    BVal n = b_tape_pick(b_int(-100));
    BVal big = b_tape_pick(b_int(1000));
    if (z.as.i == 0 && n.as.i == 0 && big.as.i >= 0 && big.as.i < 1000) {
        printf("pick-ok\n");
    }
    return 0;
"#,
    );
    assert!(ok, "out: {out}");
    assert!(out.contains("pick-ok"), "out: {out}");
}
