use std::path::PathBuf;

/// macOS's temp folder may start with the /var symlink. Use its real path so
/// fixtures exercise the requested check, rather than the linked-ancestor guard.
/// Windows keeps TEMP's spelling: canonicalization adds a device prefix.
pub fn temp_root() -> PathBuf {
    if cfg!(unix) {
        std::env::temp_dir().canonicalize().unwrap()
    } else {
        std::env::temp_dir()
    }
}
