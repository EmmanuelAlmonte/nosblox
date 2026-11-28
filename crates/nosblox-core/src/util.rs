use crate::{Error, Result};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FileIdentity {
    pub volume: u64,
    pub index: u64,
}
pub fn file_identity(file: &File) -> Result<FileIdentity> {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::{
            Foundation::HANDLE,
            Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle},
        };
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info) }
            .map_err(|e| Error::new("FILE_IDENTITY", e.to_string()))?;
        Ok(FileIdentity {
            volume: info.dwVolumeSerialNumber as u64,
            index: ((info.nFileIndexHigh as u64) << 32) | info.nFileIndexLow as u64,
        })
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let metadata = file.metadata()?;
        Ok(FileIdentity {
            volume: metadata.dev(),
            index: metadata.ino(),
        })
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = file;
        Err(Error::new(
            "UNSUPPORTED_PLATFORM",
            "Filesystem identity is required for deployment",
        ))
    }
}
pub struct InstallationGuard {
    #[cfg(windows)]
    handle: windows::Win32::Foundation::HANDLE,
    /// The locked file; closing it releases the lock.
    #[cfg(unix)]
    file: File,
    /// Where the lock file lives; removed again before the lock is released.
    #[cfg(unix)]
    path: PathBuf,
}
impl Drop for InstallationGuard {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            let _ = windows::Win32::System::Threading::ReleaseMutex(self.handle);
            let _ = windows::Win32::Foundation::CloseHandle(self.handle);
        }
        // Remove the lock file while it is still locked, so lock files do not pile up
        // in the temp folder (RV5). A taker that opened this file before the removal
        // finds, after locking it, that the path no longer names it and starts over
        // (`installation_lock`). Remove only the file this guard holds.
        #[cfg(unix)]
        if lock_path_names(&self.path, &self.file) {
            let _ = fs::remove_file(&self.path);
        }
    }
}
/// True when `path` still names the open file `file` (same device and inode).
#[cfg(unix)]
fn lock_path_names(path: &Path, file: &File) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (fs::symlink_metadata(path), file.metadata()) {
        (Ok(at_path), Ok(held)) => at_path.dev() == held.dev() && at_path.ino() == held.ino(),
        _ => false,
    }
}
/// The per-user lock file of one installation root (unix). Public for tests.
#[cfg(unix)]
#[doc(hidden)]
pub fn installation_lock_path(root: &Path) -> Result<PathBuf> {
    // Keyed like the Windows mutex (lower case: the default macOS volume is
    // case-insensitive too).
    let key = sha256(
        root.canonicalize()?
            .to_string_lossy()
            .to_lowercase()
            .as_bytes(),
    );
    Ok(std::env::temp_dir().join(format!("nosblox-installation-{key}.lock")))
}
pub fn installation_lock(root: &Path) -> Result<InstallationGuard> {
    #[cfg(windows)]
    {
        use windows::{
            Win32::{
                Foundation::{CloseHandle, WAIT_ABANDONED, WAIT_OBJECT_0},
                System::Threading::{CreateMutexW, WaitForSingleObject},
            },
            core::PCWSTR,
        };
        let key = sha256(
            root.canonicalize()?
                .to_string_lossy()
                .to_ascii_lowercase()
                .as_bytes(),
        );
        let name: Vec<u16> = format!("Local\\nosblox-installation-{key}")
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let handle = unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) }
            .map_err(|e| Error::new("INSTALLATION_BUSY", e.to_string()))?;
        let result = unsafe { WaitForSingleObject(handle, 0) };
        if result != WAIT_OBJECT_0 && result != WAIT_ABANDONED {
            unsafe {
                let _ = CloseHandle(handle);
            }
            return Err(Error::new(
                "INSTALLATION_BUSY",
                "Another nosblox operation owns this installation",
            ));
        }
        Ok(InstallationGuard { handle })
    }
    #[cfg(unix)]
    {
        // An advisory lock on a per-user temp file. The holder removes the file
        // before it lets go, so a taker checks after locking that the path still
        // names the file it locked; if not, the file it opened was already released
        // and removed, and it starts over with the file now at the path.
        let path = installation_lock_path(root)?;
        for _ in 0..8 {
            // A link at the lock path would be followed by `open` but never match the
            // locked file, so say what it is instead of retrying.
            if fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
                return Err(Error::new(
                    "INSTALLATION_BUSY",
                    format!(
                        "The installation lock {} is a symbolic link; nosblox does not follow it",
                        path.display()
                    ),
                ));
            }
            let file = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(&path)?;
            match file.try_lock() {
                Ok(()) => {
                    if lock_path_names(&path, &file) {
                        return Ok(InstallationGuard { file, path });
                    }
                }
                Err(fs::TryLockError::WouldBlock) => {
                    return Err(Error::new(
                        "INSTALLATION_BUSY",
                        "Another nosblox operation owns this installation",
                    ));
                }
                Err(fs::TryLockError::Error(error)) => {
                    return Err(Error::new("INSTALLATION_BUSY", error.to_string()));
                }
            }
        }
        Err(Error::new(
            "INSTALLATION_BUSY",
            "Another nosblox operation kept taking and releasing this installation; try again",
        ))
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = root;
        Ok(InstallationGuard {})
    }
}
fn protected_read(path: &Path) -> Result<File> {
    reject_link(path)?;
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1 | 4).custom_flags(0x0020_0000);
    }
    Ok(options.open(path)?)
}
fn handle_hash(file: &mut File) -> Result<String> {
    use std::io::{Seek, SeekFrom};
    file.seek(SeekFrom::Start(0))?;
    let mut digest = Sha256::new();
    let mut bytes = [0_u8; 65536];
    loop {
        let n = file.read(&mut bytes)?;
        if n == 0 {
            break;
        }
        digest.update(&bytes[..n]);
    }
    Ok(format!("{:x}", digest.finalize()))
}
/// Protect ordinary writers during commit; compare identity/hash on every retry.
pub fn checked_replace(
    source: &Path,
    destination: &Path,
    expected: Option<&str>,
    owned_source: &FileIdentity,
    source_sha256: &str,
) -> Result<()> {
    if !source.is_absolute() || !destination.is_absolute() {
        return Err(Error::new(
            "PATH_ESCAPE",
            "Commit source and destination must be absolute declared paths; cwd-relative writes are refused",
        ));
    }
    // Rename APIs may require write sharing on the replacement source. Its exact
    // identity is still checked before commit; the destination denies writers.
    let mut source_options = OpenOptions::new();
    source_options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        source_options
            .access_mode(0xc001_0000)
            .share_mode(1 | 4)
            .custom_flags(0x0020_0000);
    }
    let mut source_guard = source_options.open(source)?;
    if file_identity(&source_guard)? != *owned_source
        || handle_hash(&mut source_guard)? != source_sha256
    {
        return Err(Error::new(
            "OWNERSHIP",
            "Staging commit handle differs from its recorded identity or pinned image bytes",
        ));
    }
    for attempt in 0..20 {
        let mut guard = if expected.is_some() {
            match protected_read(destination) {
                Ok(file) => Some(file),
                Err(error) if matches!(error.code, "IO") && attempt < 19 => {
                    std::thread::sleep(Duration::from_millis(25));
                    continue;
                }
                Err(error) => return Err(error),
            }
        } else {
            None
        };
        if let Some(file) = &mut guard {
            let expected = expected.unwrap();
            if handle_hash(file)? != expected
                || file_identity(file)? != file_identity(&protected_read(destination)?)?
            {
                return Err(Error::new(
                    "TOUCHED_DRIFT",
                    "Destination changed before atomic commit; preserve intervening edits",
                ));
            }
        } else if destination.exists() {
            return Err(Error::new(
                "TOUCHED_DRIFT",
                "Previously absent destination appeared; preserving it",
            ));
        }
        if file_identity(&source_guard)? != file_identity(&File::open(source)?)? {
            return Err(Error::new(
                "OWNERSHIP",
                "Staging file identity changed before commit",
            ));
        }
        #[cfg(windows)]
        {
            use std::os::windows::{ffi::OsStrExt, io::AsRawHandle};
            use windows::Win32::{
                Foundation::HANDLE,
                Storage::FileSystem::{
                    FILE_RENAME_INFO, FileRenameInfoEx, SetFileInformationByHandle,
                },
            };
            if source.parent() != destination.parent() {
                return Err(Error::new(
                    "PATH_ESCAPE",
                    "Guarded staging replacement must stay in one directory",
                ));
            }
            // SetFileInformationByHandle resolves a bare filename against the
            // caller's cwd. Always pass the complete declared destination path.
            let name: Vec<u16> = destination.as_os_str().encode_wide().collect();
            let offset = std::mem::offset_of!(FILE_RENAME_INFO, FileName);
            let length = offset + name.len() * 2;
            let mut buffer = vec![0_u64; (length + 2).div_ceil(8)];
            let info = buffer.as_mut_ptr().cast::<FILE_RENAME_INFO>();
            // SAFETY: aligned storage includes the full trailing UTF-16 filename.
            // REPLACE_IF_EXISTS | POSIX_SEMANTICS lets our atomic rename commit
            // while the original handle denies ordinary writers.
            let result = unsafe {
                (*info).Anonymous.Flags = if expected.is_some() { 3 } else { 0 };
                (*info).FileNameLength = (name.len() * 2) as u32;
                std::ptr::copy_nonoverlapping(
                    name.as_ptr(),
                    info.cast::<u8>().add(offset).cast::<u16>(),
                    name.len(),
                );
                SetFileInformationByHandle(
                    HANDLE(source_guard.as_raw_handle()),
                    FileRenameInfoEx,
                    info.cast(),
                    length as u32,
                )
            };
            match result {
                Ok(()) => {
                    source_guard.sync_all()?;
                    return Ok(());
                }
                Err(error)
                    if matches!(error.code().0 as u32 & 0xffff, 5 | 32 | 33) && attempt < 19 => {}
                Err(error) if matches!(error.code().0 as u32 & 0xffff, 80 | 183) => {
                    return Err(Error::new(
                        "TOUCHED_DRIFT",
                        "Destination appeared during commit; preserving it",
                    ));
                }
                Err(error) => return Err(Error::new("ATOMIC_REPLACE", error.to_string())),
            }
        }
        #[cfg(not(windows))]
        {
            if expected.is_some() {
                fs::rename(source, destination)?;
            } else {
                fs::hard_link(source, destination)?;
                fs::remove_file(source)?;
            }
            return Ok(());
        }
        #[cfg(windows)]
        std::thread::sleep(Duration::from_millis(25));
    }
    Err(Error::new(
        "ATOMIC_REPLACE",
        "Sharing violation deadline expired; no unchecked overwrite occurred",
    ))
}

pub fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
pub fn sha256_file(path: &Path) -> Result<String> {
    let mut file = File::open(path)?;
    let before = file.metadata()?;
    if !before.is_file() {
        return Err(Error::new("UNSAFE_FILE", "Expected a regular file"));
    }
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 65536];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    let after = file.metadata()?;
    if before.len() != after.len() || before.modified()? != after.modified()? {
        return Err(Error::new("FILE_CHANGED", "File changed while hashing"));
    }
    Ok(format!("{:x}", hasher.finalize()))
}
pub fn valid_hash(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|v| v.is_ascii_digit() || (b'a'..=b'f').contains(&v))
}
pub fn validate_rel(value: &str) -> Result<()> {
    if value.is_empty()
        || value.len() > 4096
        || value.starts_with('/')
        || value.contains('\\')
        || value.contains(':')
        || value.bytes().any(|b| b < 32 || b == 127)
    {
        return Err(Error::new(
            "PATH_ESCAPE",
            format!("Unsafe relative path: {value:?}"),
        ));
    }
    for part in value.split('/') {
        let stem = part.split('.').next().unwrap_or("").to_ascii_uppercase();
        if part.is_empty()
            || part == "."
            || part == ".."
            || part.ends_with(['.', ' '])
            || part.contains(['*', '?', '"', '<', '>', '|'])
            || matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || ((stem.starts_with("COM") || stem.starts_with("LPT"))
                && stem.len() == 4
                && matches!(stem.as_bytes()[3], b'1'..=b'9'))
        {
            return Err(Error::new(
                "PATH_ESCAPE",
                format!("Unsafe path component: {part:?}"),
            ));
        }
    }
    Ok(())
}
pub fn reject_link(path: &Path) -> Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    if metadata.file_type().is_symlink() {
        return Err(Error::new("PATH_ESCAPE", "Symbolic link is not allowed"));
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return Err(Error::new("PATH_ESCAPE", "Reparse point is not allowed"));
        }
    }
    Ok(())
}
pub fn safe_join(root: &Path, rel: &str) -> Result<PathBuf> {
    validate_rel(rel)?;
    reject_link(root)?;
    let canonical = root.canonicalize()?;
    let mut current = root.to_path_buf();
    for part in rel.split('/') {
        current.push(part);
        match fs::symlink_metadata(&current) {
            Ok(_) => {
                reject_link(&current)?;
                if !current.canonicalize()?.starts_with(&canonical) {
                    return Err(Error::new("PATH_ESCAPE", "Path leaves declared root"));
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(current)
}
pub fn unique_id() -> String {
    // The clock alone can repeat within one process (Windows ticks are 100 ns),
    // so a process-wide counter keeps concurrent callers distinct.
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    format!(
        "{}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
        COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    )
}
/// Convert only at a child-process boundary, after canonical filesystem checks.
/// Refuse names whose meaning changes when the verbatim prefix is removed.
#[cfg(windows)]
pub fn ordinary_child_path(path: &Path) -> Result<PathBuf> {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    let input: Vec<u16> = path.as_os_str().encode_wide().collect();
    let verbatim = input.starts_with(&[92, 92, 63, 92]);
    let ordinary = if verbatim { &input[4..] } else { &input[..] };
    let refuse = |reason| {
        Error::new(
            "LAUNCH_PATH",
            format!("Cannot pass {path:?} to a child: {reason}"),
        )
    };
    if ordinary.len() < 3
        || !matches!(ordinary[0], 65..=90 | 97..=122)
        || ordinary[1] != 58
        || !matches!(ordinary[2], 92 | 47)
        || (verbatim && ordinary.contains(&47))
    {
        return Err(refuse(
            "an absolute local drive path is required; UNC, device and other namespaces are refused",
        ));
    }
    // MAX_PATH includes the terminating NUL. Count UTF-16 units, not UTF-8 bytes.
    if ordinary.len() >= 260 {
        return Err(refuse(
            "ordinary path plus NUL exceeds MAX_PATH (260); shorten the path",
        ));
    }
    let mut components = ordinary[3..].split(|ch| matches!(ch, 92 | 47)).peekable();
    while let Some(part) = components.next() {
        // A final separator is harmless; repeated separators change verbatim semantics.
        if part.is_empty() {
            if components.peek().is_some() {
                return Err(refuse("Win32 would collapse repeated separators"));
            }
            continue;
        }
        if part.ends_with(&[46])
            || part.ends_with(&[32])
            || part
                .iter()
                .any(|ch| matches!(ch, 0..=31 | 34 | 42 | 58 | 60 | 62 | 63 | 124))
        {
            return Err(refuse(
                "Win32 would reinterpret an unsafe component (dot, space, traversal or special character)",
            ));
        }
        // Reserved device stems remain reserved with an extension or spaces before it.
        let stem: Vec<u16> = part
            .split(|ch| *ch == 46)
            .next()
            .unwrap()
            .iter()
            .copied()
            .map(|ch| {
                if (97..=122).contains(&ch) {
                    ch - 32
                } else {
                    ch
                }
            })
            .collect();
        let stem = &stem[..stem.iter().rposition(|ch| *ch != 32).map_or(0, |i| i + 1)];
        if ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"]
            .iter()
            .any(|name| stem.iter().copied().eq(name.encode_utf16()))
            || (stem.len() == 4
                && (stem.starts_with(&[67, 79, 77]) || stem.starts_with(&[76, 80, 84]))
                && matches!(stem[3], 49..=57 | 185 | 178 | 179))
        {
            return Err(refuse("reserved Win32 device name; rename the component"));
        }
    }
    Ok(PathBuf::from(std::ffi::OsString::from_wide(ordinary)))
}
/// Off Windows there is no verbatim prefix: an absolute path is passed as is.
#[cfg(not(windows))]
pub fn ordinary_child_path(path: &Path) -> Result<PathBuf> {
    if !path.is_absolute() {
        return Err(Error::new(
            "LAUNCH_PATH",
            format!("Cannot pass {path:?} to a child: an absolute path is required"),
        ));
    }
    Ok(path.to_path_buf())
}

#[cfg(all(test, windows))]
mod child_path_tests {
    use super::*;

    fn refused(path: &str) {
        let error = ordinary_child_path(Path::new(path)).unwrap_err();
        assert_eq!(error.code, "LAUNCH_PATH", "{path:?}");
        assert!(error.message.contains("Cannot pass"));
    }

    #[test]
    fn verbatim_disk_becomes_ordinary() {
        assert_eq!(
            ordinary_child_path(Path::new(r"\\?\G:\Games\Skyrim Special Edition\loader.exe"))
                .unwrap(),
            Path::new(r"G:\Games\Skyrim Special Edition\loader.exe")
        );
    }

    #[test]
    fn ordinary_drive_paths_are_unchanged() {
        for path in [
            r"C:\",
            r"g:\Games\Skyrim Special Edition\",
            r"C:\日本語\file.exe",
            "C:/Games/file.exe",
        ] {
            assert_eq!(
                ordinary_child_path(Path::new(path)).unwrap().as_os_str(),
                path
            );
        }
    }

    #[test]
    fn unc_namespaces_are_refused() {
        for path in [
            r"\\?\UNC\server\share\loader.exe",
            r"\\server\share\loader.exe",
        ] {
            refused(path);
        }
    }

    #[test]
    fn device_namespaces_are_refused() {
        for path in [
            r"\\.\C:\Games\loader.exe",
            r"\\?\GLOBALROOT\Device\disk",
            r"\\?\Volume{example}\loader.exe",
            r"\??\C:\loader.exe",
        ] {
            refused(path);
        }
    }

    #[test]
    fn max_path_includes_nul_and_counts_utf16_units() {
        let maximum = format!("C:\\{}", "a".repeat(256));
        assert_eq!(
            ordinary_child_path(Path::new(&maximum)).unwrap(),
            Path::new(&maximum)
        );
        refused(&format!("{maximum}a"));
        refused(&format!(r"\\?\{maximum}a"));
        let unicode = format!("C:\\{}", "😀".repeat(128));
        assert!(ordinary_child_path(Path::new(&unicode)).is_ok());
        refused(&format!("{unicode}a"));
    }

    #[test]
    fn trailing_dot_and_space_are_refused() {
        for tail in [
            r"folder.\loader.exe",
            r"folder \loader.exe",
            "loader.exe.",
            "loader.exe ",
        ] {
            refused(&format!(r"\\?\C:\{tail}"));
            refused(&format!(r"C:\{tail}"));
        }
    }

    #[test]
    fn reserved_names_and_extensions_are_refused() {
        for tail in [
            "CON",
            "nul.txt",
            "AUX",
            "PRN",
            "COM1",
            "LPT9.log",
            "COM¹",
            "LPT².txt",
            "COM³",
            "CON .txt",
            "CONIN$",
            "CONOUT$",
        ] {
            refused(&format!(r"\\?\C:\{tail}\loader.exe"));
            refused(&format!(r"C:\{tail}\loader.exe"));
        }
        assert!(ordinary_child_path(Path::new(r"C:\CONsole\COM10.exe")).is_ok());
    }

    #[test]
    fn traversal_and_ambiguous_paths_are_refused() {
        for path in [
            r"\\?\C:\Games\..\loader.exe",
            r"C:\Games\.\loader.exe",
            r"C:\Games\\loader.exe",
            r"C:loader.exe",
            r"\loader.exe",
            r"\\?\C:\Games/loader.exe",
            r"C:\loader.exe:stream",
            "C:\\loader\0.exe",
        ] {
            refused(path);
        }
    }
}

/// Internal helper processes never inherit any parent handles.
#[cfg(windows)]
pub struct NoHandleChild {
    handle: windows::Win32::Foundation::HANDLE,
}
#[cfg(windows)]
impl Drop for NoHandleChild {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(self.handle);
        }
    }
}
#[cfg(windows)]
impl NoHandleChild {
    /// Only for the exact helper this instance created; never used for recovery/game trees.
    pub fn terminate_owned_helper(&self) -> Result<()> {
        unsafe { windows::Win32::System::Threading::TerminateProcess(self.handle, 1) }
            .map_err(|e| Error::new("PROCESS_STOP", e.to_string()))
    }
    pub fn try_wait(&self) -> Result<Option<u32>> {
        use windows::Win32::{
            Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
            System::Threading::{GetExitCodeProcess, WaitForSingleObject},
        };
        let result = unsafe { WaitForSingleObject(self.handle, 0) };
        if result == WAIT_TIMEOUT {
            return Ok(None);
        }
        if result != WAIT_OBJECT_0 {
            return Err(Error::new(
                "PROCESS_WAIT",
                "Cannot inspect owned helper exit",
            ));
        }
        let mut code = 0;
        unsafe { GetExitCodeProcess(self.handle, &mut code) }
            .map_err(|e| Error::new("PROCESS_WAIT", e.to_string()))?;
        Ok(Some(code))
    }
    pub fn wait(&self) -> Result<u32> {
        loop {
            if let Some(code) = self.try_wait()? {
                return Ok(code);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}
#[cfg(windows)]
pub fn quote_windows(value: &std::ffi::OsStr) -> Result<Vec<u16>> {
    use std::os::windows::ffi::OsStrExt;
    let input: Vec<u16> = value.encode_wide().collect();
    if input.contains(&0) {
        return Err(Error::new("PROCESS_ARGUMENT", "NUL in internal argument"));
    }
    let mut output = vec![b'"' as u16];
    let mut slashes = 0;
    for ch in input {
        if ch == b'\\' as u16 {
            slashes += 1;
            continue;
        }
        if ch == b'"' as u16 {
            output.extend(std::iter::repeat_n(b'\\' as u16, slashes * 2 + 1));
        } else {
            output.extend(std::iter::repeat_n(b'\\' as u16, slashes));
        }
        slashes = 0;
        output.push(ch);
    }
    output.extend(std::iter::repeat_n(b'\\' as u16, slashes * 2));
    output.push(b'"' as u16);
    Ok(output)
}
#[cfg(windows)]
pub fn spawn_no_handles(
    exe: &Path,
    args: &[std::ffi::OsString],
    environment: &[(std::ffi::OsString, std::ffi::OsString)],
) -> Result<NoHandleChild> {
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        Win32::{
            Foundation::CloseHandle,
            System::Threading::{
                CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, PROCESS_INFORMATION,
                STARTUPINFOW,
            },
        },
        core::{PCWSTR, PWSTR},
    };
    if !exe.is_absolute() {
        return Err(Error::new(
            "PROCESS_ARGUMENT",
            "Internal executable must be absolute",
        ));
    }
    reject_link(exe)?;
    let exe = ordinary_child_path(exe)?;
    let cwd = ordinary_child_path(&std::env::current_dir()?)?;
    let cwd: Vec<u16> = cwd.as_os_str().encode_wide().chain(Some(0)).collect();
    let image: Vec<u16> = exe.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut command = quote_windows(exe.as_os_str())?;
    for arg in args {
        command.push(b' ' as u16);
        command.extend(quote_windows(arg)?);
    }
    command.push(0);
    let mut env = Vec::new();
    let mut sorted = environment.iter().collect::<Vec<_>>();
    sorted.sort_by_key(|(key, _)| key.to_string_lossy().to_ascii_uppercase());
    for (key, value) in sorted {
        let k: Vec<u16> = key.encode_wide().collect();
        let v: Vec<u16> = value.encode_wide().collect();
        if k.is_empty() || k.contains(&0) || k.contains(&(b'=' as u16)) || v.contains(&0) {
            return Err(Error::new(
                "PROCESS_ENVIRONMENT",
                "Invalid internal environment",
            ));
        }
        env.extend(k);
        env.push(b'=' as u16);
        env.extend(v);
        env.push(0);
    }
    env.push(0);
    if env.len() == 1 {
        env.push(0);
    }
    let startup = STARTUPINFOW {
        cb: std::mem::size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };
    let mut process = PROCESS_INFORMATION::default();
    unsafe {
        CreateProcessW(
            PCWSTR(image.as_ptr()),
            PWSTR(command.as_mut_ptr()),
            None,
            None,
            false,
            CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT,
            Some(env.as_ptr().cast()),
            PCWSTR(cwd.as_ptr()),
            &startup,
            &mut process,
        )
    }
    .map_err(|e| Error::new("PROCESS_START", e.to_string()))?;
    unsafe {
        let _ = CloseHandle(process.hThread);
    }
    Ok(NoHandleChild {
        handle: process.hProcess,
    })
}
/// The per-user folder for application data: `%LOCALAPPDATA%` on Windows,
/// `~/Library/Application Support` on macOS (docs/design/macos.md).
pub fn local_data_root() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Application Support"))
    } else {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    }
}
pub fn data_dir() -> Result<PathBuf> {
    let path = if let Some(value) = std::env::var_os("NOSBLOX_DATA_DIR") {
        PathBuf::from(value)
    } else {
        local_data_root()
            .ok_or_else(|| {
                Error::new(
                    "DATA_DIR",
                    if cfg!(target_os = "macos") {
                        "Set NOSBLOX_DATA_DIR or HOME"
                    } else {
                        "Set NOSBLOX_DATA_DIR or LOCALAPPDATA"
                    },
                )
            })?
            .join("nosblox")
    };
    if !path.is_absolute() {
        return Err(Error::new("DATA_DIR", "Data directory must be absolute"));
    }
    Ok(path)
}
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    if !path.is_absolute() {
        return Err(Error::new(
            "PATH_ESCAPE",
            "Atomic write target must be absolute",
        ));
    }
    let parent = path
        .parent()
        .ok_or_else(|| Error::new("PATH_ESCAPE", "Missing parent"))?;
    fs::create_dir_all(parent)?;
    reject_link(parent)?;
    let temp = parent.join(format!(".nosblox-{}.tmp", unique_id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    let result = atomic_replace(&temp, path);
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result?;
    #[cfg(not(windows))]
    File::open(parent)?.sync_all()?;
    Ok(())
}
pub fn atomic_replace(source: &Path, destination: &Path) -> Result<()> {
    if !source.is_absolute() || !destination.is_absolute() {
        return Err(Error::new(
            "PATH_ESCAPE",
            "Atomic replacement paths must be absolute",
        ));
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows::{
            Win32::Storage::FileSystem::{
                MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
            },
            core::PCWSTR,
        };
        let source: Vec<u16> = source.as_os_str().encode_wide().chain(Some(0)).collect();
        let destination: Vec<u16> = destination
            .as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect();
        for attempt in 0..20 {
            match unsafe {
                MoveFileExW(
                    PCWSTR(source.as_ptr()),
                    PCWSTR(destination.as_ptr()),
                    MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
                )
            } {
                Ok(()) => return Ok(()),
                Err(error)
                    if matches!(error.code().0 as u32 & 0xffff, 5 | 32 | 33) && attempt < 19 =>
                {
                    std::thread::sleep(std::time::Duration::from_millis(25))
                }
                Err(error) => return Err(Error::new("ATOMIC_REPLACE", error.to_string())),
            }
        }
        unreachable!()
    }
    #[cfg(not(windows))]
    {
        fs::rename(source, destination)?;
        Ok(())
    }
}
pub fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    reject_link(path)?;
    let file = File::open(path)?;
    if !file.metadata()?.is_file() || file.metadata()?.len() > 32 * 1024 * 1024 {
        return Err(Error::new("INVALID_JSON", "JSON exceeds file/size bound"));
    }
    let mut bytes = Vec::new();
    file.take(32 * 1024 * 1024 + 1).read_to_end(&mut bytes)?;
    Ok(serde_json::from_slice(&bytes)?)
}
/// Rights checks for the current unelevated token that never write anything.
///
/// Existing objects are opened with exactly the rights an operation needs, so the
/// file system itself decides (ACL, FILE_DELETE_CHILD on the parent for DELETE,
/// read-only media, sharing). Objects a transaction has not created yet cannot be
/// opened; their descriptor is computed from the parent's inheritable ACEs with the
/// inheritance rules the file system applies, then evaluated with AccessCheck.
#[cfg(windows)]
pub mod access {
    use crate::{Error, Result};
    use std::{
        fs::{File, OpenOptions},
        os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
        path::Path,
    };
    use windows::{
        Win32::{
            Foundation::{BOOL, CloseHandle, HANDLE},
            Security::{
                AccessCheck, CreatePrivateObjectSecurityEx, DACL_SECURITY_INFORMATION,
                DestroyPrivateObjectSecurity, DuplicateToken, GENERIC_MAPPING,
                GROUP_SECURITY_INFORMATION, GetFileSecurityW, OWNER_SECURITY_INFORMATION,
                PSECURITY_DESCRIPTOR, SEF_AVOID_OWNER_CHECK, SEF_AVOID_PRIVILEGE_CHECK,
                SEF_DACL_AUTO_INHERIT, SecurityIdentification, TOKEN_DUPLICATE, TOKEN_QUERY,
            },
            Storage::FileSystem::GetVolumeInformationByHandleW,
            System::Threading::{GetCurrentProcess, OpenProcessToken},
        },
        core::PCWSTR,
    };

    pub const FILE_READ_DATA: u32 = 0x1;
    pub const FILE_ADD_FILE: u32 = 0x2;
    pub const FILE_ADD_SUBDIRECTORY: u32 = 0x4;
    pub const FILE_DELETE_CHILD: u32 = 0x40;
    pub const FILE_READ_ATTRIBUTES: u32 = 0x80;
    pub const FILE_WRITE_ATTRIBUTES: u32 = 0x100;
    pub const DELETE: u32 = 0x1_0000;
    pub const SYNCHRONIZE: u32 = 0x10_0000;
    /// READ_CONTROL | SYNCHRONIZE | FILE_READ_DATA | FILE_READ_EA | FILE_READ_ATTRIBUTES.
    pub const FILE_GENERIC_READ: u32 = 0x12_0089;
    /// READ_CONTROL | SYNCHRONIZE | FILE_WRITE_DATA | FILE_APPEND_DATA | FILE_WRITE_EA |
    /// FILE_WRITE_ATTRIBUTES.
    pub const FILE_GENERIC_WRITE: u32 = 0x12_0116;
    const FILE_GENERIC_EXECUTE: u32 = 0x12_00a0;
    const FILE_ALL_ACCESS: u32 = 0x1f_01ff;
    const MAXIMUM_ALLOWED: u32 = 0x0200_0000;
    const FILE_PERSISTENT_ACLS: u32 = 0x8;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const ERROR_INSUFFICIENT_BUFFER: i32 = 122;
    const MAPPING: GENERIC_MAPPING = GENERIC_MAPPING {
        GenericRead: FILE_GENERIC_READ,
        GenericWrite: FILE_GENERIC_WRITE,
        GenericExecute: FILE_GENERIC_EXECUTE,
        GenericAll: FILE_ALL_ACCESS,
    };

    fn api(error: windows::core::Error) -> Error {
        Error::new("ACCESS_PROBE", error.to_string())
    }

    /// Opens an existing file or directory with exactly `rights`, sharing everything
    /// and never following a reparse point. Nothing is written.
    pub fn open_with(path: &Path, rights: u32, directory: bool) -> std::io::Result<File> {
        let mut flags = FILE_FLAG_OPEN_REPARSE_POINT;
        if directory {
            flags |= FILE_FLAG_BACKUP_SEMANTICS;
        }
        OpenOptions::new()
            .access_mode(rights)
            .share_mode(1 | 2 | 4)
            .custom_flags(flags)
            .open(path)
    }

    /// False on volumes such as FAT/exFAT, where new objects carry no ACL at all.
    pub fn persistent_acls(file: &File) -> Result<bool> {
        let mut flags = 0_u32;
        unsafe {
            GetVolumeInformationByHandleW(
                HANDLE(file.as_raw_handle()),
                None,
                None,
                None,
                Some(&mut flags),
                None,
            )
        }
        .map_err(api)?;
        Ok(flags & FILE_PERSISTENT_ACLS != 0)
    }

    /// Identification-level copy of the process token; nothing is enabled or elevated.
    pub struct Token(HANDLE);
    impl Drop for Token {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
    impl Token {
        pub fn current() -> Result<Self> {
            let mut process = HANDLE::default();
            unsafe {
                OpenProcessToken(
                    GetCurrentProcess(),
                    TOKEN_QUERY | TOKEN_DUPLICATE,
                    &mut process,
                )
            }
            .map_err(api)?;
            let mut token = HANDLE::default();
            let result = unsafe { DuplicateToken(process, SecurityIdentification, &mut token) };
            unsafe {
                let _ = CloseHandle(process);
            }
            result.map_err(api)?;
            Ok(Self(token))
        }
    }

    /// A self-relative descriptor read from disk, or one computed by inheritance.
    /// Only this module constructs one, so every pointer it holds is valid.
    pub struct Descriptor(Source);
    enum Source {
        Read(Vec<u64>),
        Computed(PSECURITY_DESCRIPTOR),
    }
    impl Drop for Descriptor {
        fn drop(&mut self) {
            if let Source::Computed(descriptor) = &self.0 {
                // SAFETY: allocated by CreatePrivateObjectSecurityEx and freed once.
                unsafe {
                    let _ = DestroyPrivateObjectSecurity(descriptor);
                }
            }
        }
    }
    impl Descriptor {
        fn pointer(&self) -> PSECURITY_DESCRIPTOR {
            match &self.0 {
                Source::Read(buffer) => PSECURITY_DESCRIPTOR(buffer.as_ptr() as *mut _),
                Source::Computed(descriptor) => *descriptor,
            }
        }
        /// Owner, group and DACL of an existing object (needs only READ_CONTROL).
        pub fn of(path: &Path) -> Result<Self> {
            let name: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
            let info = (OWNER_SECURITY_INFORMATION
                | GROUP_SECURITY_INFORMATION
                | DACL_SECURITY_INFORMATION)
                .0;
            let mut buffer: Vec<u64> = Vec::new();
            for _ in 0..4 {
                let mut needed = 0_u32;
                let pointer = if buffer.is_empty() {
                    PSECURITY_DESCRIPTOR::default()
                } else {
                    PSECURITY_DESCRIPTOR(buffer.as_mut_ptr().cast())
                };
                let length = (buffer.len() * 8) as u32;
                // SAFETY: the buffer is 8-byte aligned and exactly `length` bytes long.
                let ok = unsafe {
                    GetFileSecurityW(PCWSTR(name.as_ptr()), info, pointer, length, &mut needed)
                };
                if ok.as_bool() && !buffer.is_empty() {
                    return Ok(Self(Source::Read(buffer)));
                }
                let error = std::io::Error::last_os_error();
                if error.raw_os_error() != Some(ERROR_INSUFFICIENT_BUFFER)
                    || needed as usize <= buffer.len() * 8
                {
                    return Err(error.into());
                }
                buffer = vec![0; (needed as usize).div_ceil(8)];
            }
            Err(Error::new(
                "ACCESS_PROBE",
                "Security descriptor kept growing while it was read",
            ))
        }
        /// The descriptor a new child created here by this token would receive.
        pub fn inherited(&self, container: bool, token: &Token) -> Result<Self> {
            let mut created = PSECURITY_DESCRIPTOR::default();
            unsafe {
                CreatePrivateObjectSecurityEx(
                    self.pointer(),
                    PSECURITY_DESCRIPTOR::default(),
                    &mut created,
                    None,
                    BOOL::from(container),
                    SEF_DACL_AUTO_INHERIT | SEF_AVOID_OWNER_CHECK | SEF_AVOID_PRIVILEGE_CHECK,
                    token.0,
                    &MAPPING,
                )
            }
            .map_err(api)?;
            Ok(Self(Source::Computed(created)))
        }
        /// Every specific right this descriptor grants the token.
        pub fn granted(&self, token: &Token) -> Result<u32> {
            let mut privileges = [0_u64; 32];
            let mut length = std::mem::size_of_val(&privileges) as u32;
            let mut granted = 0_u32;
            let mut status = BOOL(0);
            unsafe {
                AccessCheck(
                    self.pointer(),
                    token.0,
                    MAXIMUM_ALLOWED,
                    &MAPPING,
                    Some(privileges.as_mut_ptr().cast()),
                    &mut length,
                    &mut granted,
                    &mut status,
                )
            }
            .map_err(api)?;
            Ok(if status.as_bool() { granted } else { 0 })
        }
    }

    /// Plain-language names for the rights in `mask`, for refusal messages.
    pub fn describe(mask: u32, directory: bool) -> String {
        let names = [
            (
                FILE_READ_DATA,
                if directory {
                    "list folder"
                } else {
                    "read data"
                },
            ),
            (
                FILE_ADD_FILE,
                if directory {
                    "create files"
                } else {
                    "write data"
                },
            ),
            (
                FILE_ADD_SUBDIRECTORY,
                if directory {
                    "create folders"
                } else {
                    "append data"
                },
            ),
            (0x8, "read extended attributes"),
            (0x10, "write extended attributes"),
            (FILE_DELETE_CHILD, "delete subfolders and files"),
            (FILE_READ_ATTRIBUTES, "read attributes"),
            (FILE_WRITE_ATTRIBUTES, "write attributes"),
            (DELETE, "delete"),
            (0x2_0000, "read permissions"),
            (SYNCHRONIZE, "synchronize"),
        ];
        let listed: Vec<_> = names
            .iter()
            .filter(|(bit, _)| mask & bit != 0)
            .map(|(_, name)| *name)
            .collect();
        if listed.is_empty() {
            format!("{mask:#x}")
        } else {
            listed.join(", ")
        }
    }
}
