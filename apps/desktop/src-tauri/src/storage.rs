//! Read-only accounting for folders nosblox owns. No file bodies or game folders are read.
use std::{
    fs::{self, Metadata},
    io::{self, ErrorKind},
    path::Path,
};

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Usage {
    pub bytes: u64,
    pub partial: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Breakdown {
    pub builds: Usage,
    pub archives: Usage,
    pub logs: Usage,
}

fn is_link(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return true; // Includes junctions and other reparse points.
        }
    }
    meta.file_type().is_symlink()
}

impl Usage {
    fn metadata(&mut self, path: &Path) -> Option<Metadata> {
        match fs::symlink_metadata(path) {
            Ok(meta) if !is_link(&meta) => Some(meta),
            Err(error) if error.kind() != ErrorKind::NotFound => {
                self.partial = true;
                None
            }
            _ => None,
        }
    }

    fn children(&mut self, path: &Path) -> Option<fs::ReadDir> {
        self.metadata(path).filter(Metadata::is_dir)?;
        match fs::read_dir(path) {
            Ok(entries) => Some(entries),
            Err(_) => {
                self.partial = true;
                None
            }
        }
    }

    fn entry(&mut self, entry: io::Result<fs::DirEntry>) -> Option<std::path::PathBuf> {
        match entry {
            Ok(entry) => Some(entry.path()),
            Err(_) => {
                self.partial = true;
                None
            }
        }
    }

    fn add(&mut self, bytes: u64) {
        match self.bytes.checked_add(bytes) {
            Some(total) => self.bytes = total,
            None => {
                self.bytes = u64::MAX;
                self.partial = true;
            }
        }
    }

    fn file(&mut self, path: &Path) {
        if let Some(meta) = self.metadata(path).filter(Metadata::is_file) {
            self.add(meta.len());
        }
    }

    fn tree(&mut self, path: &Path, depth: usize) {
        let Some(meta) = self.metadata(path) else {
            return;
        };
        if meta.is_file() {
            self.add(meta.len());
        } else if meta.is_dir() {
            if depth == 0 {
                self.partial = true;
                return;
            }
            for child in self.children(path).into_iter().flatten() {
                if let Some(child) = self.entry(child) {
                    self.tree(&child, depth - 1);
                }
            }
        }
    }
}

// Refuse malformed or linked base paths; an installation with no local data yet uses zero bytes.
pub(crate) fn measure(data: &Path) -> Option<Breakdown> {
    const MAX_DEPTH: usize = 128;
    let mut out = Breakdown::default();
    match fs::symlink_metadata(data) {
        Ok(meta) if meta.is_dir() && !is_link(&meta) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => return Some(out),
        _ => return None,
    }
    out.archives.tree(&data.join("cache"), MAX_DEPTH);
    out.archives.tree(&data.join("downloads"), MAX_DEPTH);
    out.logs.tree(&data.join("diagnostics"), MAX_DEPTH);

    let mut ports = Usage::default();
    for port in ports.children(&data.join("ports")).into_iter().flatten() {
        let Some(path) = ports.entry(port) else {
            continue;
        };
        if !ports.metadata(&path).is_some_and(|meta| meta.is_dir()) {
            continue;
        }
        out.builds.tree(&path.join("runtime"), MAX_DEPTH);
        out.builds.tree(&path.join("release"), MAX_DEPTH);
        for session in out
            .logs
            .children(&path.join("sessions"))
            .into_iter()
            .flatten()
        {
            let Some(path) = out.logs.entry(session) else {
                continue;
            };
            if !out.logs.metadata(&path).is_some_and(|meta| meta.is_dir()) {
                continue;
            }
            out.logs.file(&path.join("session.log"));
            out.logs.tree(&path.join("logs"), MAX_DEPTH);
        }
    }
    out.builds.partial |= ports.partial;
    out.logs.partial |= ports.partial;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    struct Fixture(std::path::PathBuf);
    impl Fixture {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!(
                "nosblox-storage-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }

        fn file(&self, relative: &str, content: &[u8]) {
            let path = self.0.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn measures_only_managed_builds_archives_and_logs() {
        let temp = Fixture::new();
        temp.file("ports/example/runtime/rev/build", b"123");
        temp.file("ports/example/release/pin/executable", b"12");
        temp.file("cache/digest", b"123456");
        temp.file("downloads/id/partial", b"1");
        temp.file("diagnostics/desktop.jsonl", b"1234");
        temp.file("ports/example/sessions/id/session.log", b"123");
        temp.file("ports/example/sessions/id/logs/client.log", b"12");
        temp.file("ports/example/sessions/id/private/key", b"not counted");
        temp.file("ports/example/assets/owned-game", b"not counted");
        temp.file("identities/local.json", b"not counted");
        let out = measure(&temp.0).unwrap();
        assert_eq!(
            (out.builds.bytes, out.archives.bytes, out.logs.bytes),
            (5, 7, 9)
        );
        assert!(!out.builds.partial && !out.archives.partial && !out.logs.partial);
        assert!(temp.0.join("cache/digest").exists());
    }

    #[test]
    fn missing_data_is_zero() {
        let temp = Fixture::new();
        assert_eq!(measure(&temp.0.join("missing")), Some(Breakdown::default()));
    }

    #[cfg(unix)]
    #[test]
    fn links_cannot_reach_other_data() {
        use std::os::unix::fs::symlink;
        let temp = Fixture::new();
        let outside = Fixture::new();
        outside.file("runtime/executable", b"outside");
        outside.file("file", b"outside");
        temp.file("cache/verified", b"12");
        fs::create_dir(temp.0.join("ports")).unwrap();
        symlink(&outside.0, temp.0.join("ports/linked")).unwrap();
        symlink(&outside.0, temp.0.join("diagnostics")).unwrap();
        symlink(outside.0.join("file"), temp.0.join("cache/link")).unwrap();
        symlink(&outside.0, temp.0.join("linked-root")).unwrap();
        let out = measure(&temp.0).unwrap();
        assert_eq!(
            (out.builds.bytes, out.archives.bytes, out.logs.bytes),
            (0, 2, 0)
        );
        assert_eq!(measure(&temp.0.join("linked-root")), None);
    }
}
