//! Runtime paths and exclusive writer leases.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static ROOT: OnceLock<PathBuf> = OnceLock::new();

/// Set the immutable runtime resource root before starting workers.
pub fn set_root(p: &Path) -> Result<(), String> {
    let p = p.canonicalize().map_err(|e| format!("{}: {e}", p.display()))?;
    ROOT.set(p).map_err(|_| "runtime root already configured".to_string())
}

/// Runtime resource root, defaulting to the working directory rather than the build checkout.
pub fn root() -> PathBuf {
    ROOT.get().cloned().unwrap_or_else(|| std::env::current_dir().expect("working directory unavailable"))
}

/// Exclusive ownership of an output root or file; an interrupted writer leaves its lease for review.
pub struct Lease(PathBuf);

impl Drop for Lease {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub fn lease(p: &Path) -> Result<Lease, String> {
    let p = p.with_file_name(format!("{}.lock", p.file_name().ok_or("lease needs a filename")?.to_string_lossy()));
    let mut f = std::fs::File::create_new(&p).map_err(|e| {
        format!("writer lease {}: {e}; inspect an interrupted writer before archiving its lock", p.display())
    })?;
    use std::io::Write;
    writeln!(f, "{}", std::process::id()).map_err(|e| e.to_string())?;
    Ok(Lease(p))
}
