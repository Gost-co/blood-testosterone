//! Command line interface for the `blood` toolchain.

use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "blood",
    version,
    about = "Blood toolchain (Rust rewrite) — check, build and run Blood programs"
)]
pub struct Cli {
    #[command(subcommand)]
    pub cmd: Cmd,
}

#[derive(Subcommand)]
pub enum Cmd {
    /// Scaffold a new Blood project
    New { name: String },

    /// Parse and type-check without producing a binary
    Check {
        /// .blood file or project directory (default: current directory)
        file: Option<PathBuf>,
    },

    /// Build to a native executable (cached across runs)
    Build {
        /// .blood file or project directory (default: current directory)
        file: Option<PathBuf>,
        /// Copy the built executable to this path
        #[arg(short, long)]
        out: Option<PathBuf>,
        /// Write the generated C next to the output as <out>.c
        #[arg(long)]
        emit_c: bool,
    },

    /// Build and run a program (args after `--` are passed to the program)
    Run {
        /// .blood file or project directory (default: current directory)
        file: Option<PathBuf>,
        /// Arguments forwarded to the program (after `--`)
        #[arg(last = true)]
        args: Vec<String>,
    },

    /// Build in test mode and run all `test` blocks
    Test {
        /// .blood file or project directory (default: current directory)
        file: Option<PathBuf>,
        /// Seed for deterministic randomized tests (`std.Tape` inputs)
        #[arg(long)]
        seed: Option<u64>,
    },

    /// Manage the content-addressed build cache
    Cache {
        #[command(subcommand)]
        cmd: CacheCmd,
    },
}

#[derive(Subcommand)]
pub enum CacheCmd {
    /// Remove all cached build artifacts
    Clear,
}

fn default_file() -> PathBuf {
    PathBuf::from(".")
}

/// Entry point; returns the process exit code.
pub fn run() -> i32 {
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::New { name } => match crate::driver::new_project(&name) {
            Ok(root) => {
                println!("created {} ({}, main.blood, README.md)", root.display(), name);
                println!("next:");
                println!("  cd {}", name);
                println!("  blood test");
                println!("  blood run");
                0
            }
            Err(e) => {
                eprintln!("blood: error: {}", e);
                1
            }
        },

        Cmd::Check { file } => {
            let file = file.unwrap_or_else(default_file);
            let entry = match crate::driver::resolve_entry(&file) {
                Ok(f) => f,
                Err(e) => {
                    eprintln!("blood: error: {}", e);
                    return 1;
                }
            };
            match crate::driver::read_source(&entry) {
                Ok(src) => match crate::driver::check_str(&entry.to_string_lossy(), &src) {
                    Ok((_, res)) => {
                        let warnings = crate::driver::render_diags(&res.diagnostics, &src);
                        print!("{}", warnings);
                        println!("{}: ok", entry.display());
                        0
                    }
                    Err(rendered) => {
                        print!("{}", rendered);
                        eprintln!("blood: check failed: {}", entry.display());
                        1
                    }
                },
                Err(e) => {
                    eprintln!("blood: error: {}", e);
                    1
                }
            }
        }

        Cmd::Build { file, out, emit_c } => {
            let file = file.unwrap_or_else(default_file);
            match crate::driver::build(&file, false) {
                Ok(o) => {
                    if o.cached {
                        println!("cached: {}", o.exe.display());
                    } else {
                        println!("built: {}", o.exe.display());
                    }
                    if let Some(dest) = out {
                        if let Err(e) = copy_exe(&o.exe, &dest) {
                            eprintln!("blood: error: {}", e);
                            return 1;
                        }
                        println!("copied: {}", dest.display());
                        if emit_c {
                            let c = crate::driver::emit_c_path(&file, false);
                            let c_dest = dest.with_extension("c");
                            match c.and_then(|c| std::fs::copy(&c, &c_dest).map(|_| c).map_err(|e| e.to_string())) {
                                Ok(_) => println!("c code: {}", c_dest.display()),
                                Err(e) => {
                                    eprintln!("blood: error: cannot emit C: {}", e);
                                    return 1;
                                }
                            }
                        }
                    } else if emit_c {
                        eprintln!("blood: --emit-c requires --out");
                        return 1;
                    }
                    0
                }
                Err(e) => {
                    eprint!("{}", e);
                    eprintln!("blood: build failed: {}", file.display());
                    1
                }
            }
        }

        Cmd::Run { file, args } => {
            let file = file.unwrap_or_else(default_file);
            match crate::driver::build(&file, false) {
                Ok(o) => match crate::driver::run_program(&o.exe, &args) {
                    Ok(code) => code,
                    Err(e) => {
                        eprintln!("blood: error: {}", e);
                        1
                    }
                },
                Err(e) => {
                    eprint!("{}", e);
                    eprintln!("blood: build failed: {}", file.display());
                    1
                }
            }
        }

        Cmd::Test { file, seed } => {
            let file = file.unwrap_or_else(default_file);
            match crate::driver::build(&file, true) {
                Ok(o) => {
                    let mut args: Vec<String> = Vec::new();
                    if let Some(seed) = seed {
                        args.push("--seed".to_string());
                        args.push(seed.to_string());
                    }
                    match crate::driver::run_program(&o.exe, &args) {
                    Ok(0) => 0,
                        Ok(code) => code,
                        Err(e) => {
                            eprintln!("blood: error: {}", e);
                            1
                        }
                    }
                }
                Err(e) => {
                    eprint!("{}", e);
                    eprintln!("blood: build failed: {}", file.display());
                    1
                }
            }
        }

        Cmd::Cache { cmd } => match cmd {
            CacheCmd::Clear => {
                let n = crate::cache::clear();
                println!("removed {} artifact(s) from {}", n, crate::cache::cache_dir().display());
                0
            }
        },
    }
}

fn copy_exe(from: &std::path::Path, to: &std::path::Path) -> Result<(), String> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {}", parent.display(), e))?;
    }
    std::fs::copy(from, to).map(|_| ()).map_err(|e| format!("cannot copy to {}: {}", to.display(), e))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(to, std::fs::Permissions::from_mode(0o755));
    }
    Ok(())
}
