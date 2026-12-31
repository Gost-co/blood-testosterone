//! `blood` — native executable for the Blood toolchain (Rust rewrite).

use blood_rs::cli;

fn main() {
    std::process::exit(cli::run());
}
