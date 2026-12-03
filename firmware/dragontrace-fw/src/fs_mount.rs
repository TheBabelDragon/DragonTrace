//! Target filesystem mount for persistent journals.
//! Host builds expose a no-op path helper for tests.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum FsMountError {
    #[error("mount failed: {0}")]
    Mount(String),
    #[error("path unavailable: {0}")]
    Path(String),
}

/// Ensure the journal parent directory exists and is writable.
#[cfg(not(feature = "esp-idf"))]
pub fn ensure_journal_fs(journal_path: &str) -> Result<(), FsMountError> {
    let path = std::path::Path::new(journal_path);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| FsMountError::Mount(e.to_string()))?;
    }
    Ok(())
}

/// Mount SPIFFS and ensure journal path is usable.
#[cfg(feature = "esp-idf")]
pub fn ensure_journal_fs(journal_path: &str) -> Result<(), FsMountError> {
    use esp_idf_svc::io::vfs::MountedSpiffs;
    use std::sync::OnceLock;

    static MOUNT: OnceLock<Result<(), String>> = OnceLock::new();
    let init = MOUNT.get_or_init(|| {
        match MountedSpiffs::mount("/spiffs", "storage", 4) {
            Ok(mounted) => {
                std::mem::forget(mounted);
                Ok(())
            }
            Err(e) => Err(format!("spiffs mount: {e:?}")),
        }
    });
    match init {
        Ok(()) => {
            let path = std::path::Path::new(journal_path);
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            Ok(())
        }
        Err(e) => Err(FsMountError::Mount(e.clone())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_ensure_creates_parent() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join("j.jsonl");
        ensure_journal_fs(path.to_str().unwrap()).unwrap();
        assert!(path.parent().unwrap().exists());
    }
}
