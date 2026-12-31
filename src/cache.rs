//! Content-addressed build cache.
//!
//! Generated C files and their compiled binaries are stored under a cache
//! directory keyed by a SHA-256 of (source text, build mode, backend tag).
//! A rebuild of the same source skips codegen-to-`gcc` entirely when the
//! artifact is still present.

use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};

/// Bump when codegen output or the runtime changes shape, so stale cached
/// binaries are never reused across incompatible compiler versions.
const CACHE_TAG: &str = "blood-rs/2";

/// Resolve the cache directory: `$BLOOD_CACHE_DIR` if set, otherwise the
/// platform cache dir (`~/.cache` on Linux), falling back to the temp dir.
pub fn cache_dir() -> PathBuf {
    if let Ok(d) = std::env::var("BLOOD_CACHE_DIR") {
        if !d.is_empty() {
            return PathBuf::from(d);
        }
    }
    if let Some(d) = dirs::cache_dir() {
        return d.join("blood-rs");
    }
    std::env::temp_dir().join("blood-rs-cache")
}

/// Content key for a build: hash of source text, test-mode flag and cache tag.
pub fn key(source: &str, test_mode: bool) -> String {
    let mut h = Sha256::new();
    h.update(CACHE_TAG.as_bytes());
    h.update([if test_mode { 1 } else { 0 }]);
    h.update(source.as_bytes());
    let d = h.finalize();
    hex::encode(d)[..32].to_string()
}

fn artifact_dir(key: &str) -> PathBuf {
    cache_dir().join("artifacts").join(key)
}

/// If a built artifact for `key` exists and passes its integrity check,
/// return the path to its executable. A missing or mismatched checksum
/// invalidates the entry (cache poisoning / partial writes).
pub fn lookup(key: &str) -> Option<PathBuf> {
    let exe = artifact_dir(key).join("prog");
    let sha_path = artifact_dir(key).join("prog.sha256");
    if !exe.is_file() || !sha_path.is_file() {
        return None;
    }
    let recorded = fs::read_to_string(&sha_path).ok()?;
    let bytes = fs::read(&exe).ok()?;
    let mut h = Sha256::new();
    h.update(&bytes);
    let actual = hex::encode(h.finalize());
    if recorded.trim() != actual {
        return None;
    }
    Some(exe)
}

/// Store generated C and the compiled executable in the cache.
/// Returns the path of the stored executable.
pub fn store(key: &str, c_text: &str, compiled: &Path) -> std::io::Result<PathBuf> {
    let dir = artifact_dir(key);
    fs::create_dir_all(&dir)?;
    // The artifact directory is private to the invoking user, so a
    // concurrent local user cannot swap the cached binary between the
    // integrity check and execution.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
    }
    fs::write(dir.join("out.c"), c_text)?;
    let exe = dir.join("prog");
    if compiled != exe {
        let _ = fs::remove_file(&exe);
        // Copy (not hard link): the compiled binary lives in a private temp
        // dir that is deleted right after, and a copy cannot be mutated
        // through another path.
        fs::copy(compiled, &exe)?;
    }
    // Record the executable's checksum so `lookup` can detect tampering.
    let bytes = fs::read(&exe)?;
    let mut h = Sha256::new();
    h.update(&bytes);
    fs::write(dir.join("prog.sha256"), hex::encode(h.finalize()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&exe, fs::Permissions::from_mode(0o755));
    }
    Ok(exe)
}

/// Path of the generated C file for a key (for `--emit-c` / debugging).
pub fn c_path(key: &str) -> PathBuf {
    artifact_dir(key).join("out.c")
}

/// Remove every cached artifact. Returns the number of artifact dirs removed.
pub fn clear() -> usize {
    let artifacts = cache_dir().join("artifacts");
    let mut removed = 0;
    if let Ok(entries) = fs::read_dir(&artifacts) {
        for e in entries.flatten() {
            if e.path().is_dir() {
                if fs::remove_dir_all(e.path()).is_ok() {
                    removed += 1;
                }
            } else {
                let _ = fs::remove_file(e.path());
            }
        }
    }
    removed
}

/// Tests mutate the process-global `BLOOD_CACHE_DIR` env var; this mutex
/// serializes every test that touches it (shared with driver tests via the
/// lib test target).
#[cfg(test)]
pub(crate) static CACHE_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_roundtrip() {
        // BLOOD_CACHE_DIR is process-global; hold the lock for the whole test.
        let _guard = CACHE_ENV_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let dir = std::env::temp_dir().join(format!("blood-cache-test-{}", std::process::id()));
        std::env::set_var("BLOOD_CACHE_DIR", &dir);

        let src = "namespace demo\n";
        let k1 = key(src, false);
        let k2 = key(src, true);
        let k3 = key("namespace other\n", false);
        assert_ne!(k1, k2);
        assert_ne!(k1, k3);
        assert_eq!(k1, key(src, false));

        assert!(lookup(&k1).is_none());
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("fake-prog");
        std::fs::write(&fake, "#!/bin/sh\n").unwrap();
        let stored = store(&k1, "// c text", &fake).unwrap();
        assert!(lookup(&k1).is_some());
        assert_eq!(lookup(&k1).unwrap(), stored);
        assert!(stored.is_file());
        let c = std::fs::read_to_string(c_path(&k1)).unwrap();
        assert_eq!(c, "// c text");

        let n = clear();
        assert!(n >= 1);
        assert!(lookup(&k1).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
