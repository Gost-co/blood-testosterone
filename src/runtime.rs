//! Embedded native runtime support.
//!
//! The C backend (`codegen.rs`) embeds this header verbatim into every
//! generated translation unit, so the compiler ships its own runtime and
//! needs no external library beyond libc and libm.

/// The native C runtime (single-header, compiled together with generated code).
pub const RUNTIME_C: &str = include_str!("../runtime/blood_rt.h");

/// Extra `#pragma` banner emitted at the top of generated C files.
pub const PRAGMAS: &str = "\
#pragma GCC diagnostic ignored \"-Wunused-function\"
#pragma GCC diagnostic ignored \"-Wunused-variable\"
#pragma GCC diagnostic ignored \"-Wunused-but-set-variable\"
#pragma GCC diagnostic ignored \"-Wunused-parameter\"
#pragma GCC diagnostic ignored \"-Wpointer-sign\"
";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_embeds_and_has_entry_helpers() {
        assert!(RUNTIME_C.contains("b_init"));
        assert!(RUNTIME_C.contains("b_show"));
        assert!(RUNTIME_C.contains("b_register_variant"));
    }
}
