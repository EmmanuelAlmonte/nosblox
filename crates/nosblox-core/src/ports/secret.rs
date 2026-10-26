//! Secret files of a lobby host or joiner session (docs/design/ports-m4.md slice 2,
//! JF2, JF3 and "Stop and cleanup"; SD8).
//!
//! The join code, the lobby host token and the invite exist only in files this
//! module creates new in a session folder, readable by the current user alone,
//! and in memory. Nothing here prints them, logs them or puts them in an error.
//! At every session end the session host scans the other files of the session
//! folder for the code ([`scan_for_code`]), then deletes the secret files
//! ([`remove_secrets`]).

use crate::{Error, Result};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

/// The join code (`--join-token-file`, `--join-code-file`): 20 canonical Crockford characters.
pub const JOIN_CODE_FILE: &str = "join-code.token";
/// The lobby host token (`--lobby-host-token-file`): 32 lowercase hex.
pub const LOBBY_TOKEN_FILE: &str = "lobby-host.token";
/// The host's `t6-join-invite/v1`, read only by `port-invite`.
pub const INVITE_FILE: &str = "join-invite.json";
/// Every secret file a session folder may hold; the code scan skips exactly these.
pub const SECRET_FILES: [&str; 3] = [JOIN_CODE_FILE, LOBBY_TOKEN_FILE, INVITE_FILE];
pub const CODE_LEN: usize = 20;
/// Crockford base32 without I, L, O and U (BO2Rust `join_code.rs`).
const CROCKFORD: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// Bounds of the code scan: entries visited and folder depth.
const MAX_SCAN_ENTRIES: usize = 100_000;
const MAX_SCAN_DEPTH: usize = 16;
const SCAN_CHUNK: usize = 64 * 1024;

/// Bytes from the operating system's generator.
pub fn random_bytes(buffer: &mut [u8]) -> Result<()> {
    #[cfg(windows)]
    {
        #[link(name = "bcryptprimitives", kind = "raw-dylib")]
        unsafe extern "system" {
            fn ProcessPrng(data: *mut u8, len: usize) -> i32;
        }
        if unsafe { ProcessPrng(buffer.as_mut_ptr(), buffer.len()) } == 0 {
            return Err(Error::new("TOKEN", "OS random generator failed"));
        }
    }
    #[cfg(not(windows))]
    {
        fs::File::open("/dev/urandom")?.read_exact(buffer)?;
    }
    Ok(())
}

/// A fresh join code: 20 symbols, each 5 bits of one OS-random byte (100 bits).
pub fn new_join_code() -> Result<String> {
    let mut bytes = [0u8; CODE_LEN];
    random_bytes(&mut bytes)?;
    Ok(bytes
        .iter()
        .map(|byte| char::from(CROCKFORD[usize::from(byte & 31)]))
        .collect())
}

/// `^[0-9A-HJKMNP-TV-Z]{20}$`: canonical, upper case, no grouping.
pub fn valid_join_code(code: &str) -> bool {
    code.len() == CODE_LEN && code.bytes().all(|byte| CROCKFORD.contains(&byte))
}

/// The forms a code may be written in: canonical, grouped (`XXXXX-XXXXX-…`) and
/// both in lower case.
pub fn code_forms(code: &str) -> Vec<String> {
    let grouped = code
        .as_bytes()
        .chunks(5)
        .map(|chunk| String::from_utf8_lossy(chunk).into_owned())
        .collect::<Vec<_>>()
        .join("-");
    let mut forms = vec![
        code.to_owned(),
        grouped.clone(),
        code.to_ascii_lowercase(),
        grouped.to_ascii_lowercase(),
    ];
    forms.dedup();
    forms
}

fn holds(haystack: &[u8], forms: &[String]) -> bool {
    forms.iter().any(|form| {
        let needle = form.as_bytes();
        !needle.is_empty()
            && haystack.len() >= needle.len()
            && haystack
                .windows(needle.len())
                .any(|window| window == needle)
    })
}

/// True if `text` holds `code` in any of its [`code_forms`].
pub fn text_holds_code(text: &str, code: &str) -> bool {
    holds(text.as_bytes(), &code_forms(code))
}

/// The result of a code scan, recorded as `codeScan` (never the code itself).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CodeScan {
    Clean,
    /// Session-relative paths of the files that hold the code.
    Found(Vec<String>),
}
impl std::fmt::Display for CodeScan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Clean => f.write_str("clean"),
            Self::Found(names) => write!(f, "found: {}", names.join(", ")),
        }
    }
}

fn file_holds(path: &Path, forms: &[String]) -> Result<bool> {
    let longest = forms.iter().map(String::len).max().unwrap_or(0);
    let mut file = fs::File::open(path)?;
    let mut window: Vec<u8> = Vec::with_capacity(SCAN_CHUNK + longest);
    let mut chunk = vec![0u8; SCAN_CHUNK];
    loop {
        let read = file.read(&mut chunk)?;
        if read == 0 {
            return Ok(false);
        }
        window.extend_from_slice(&chunk[..read]);
        if holds(&window, forms) {
            return Ok(true);
        }
        // Keep the tail so a code split across two reads is still found.
        let keep = longest.saturating_sub(1).min(window.len());
        window.drain(..window.len() - keep);
    }
}

fn is_link(metadata: &fs::Metadata) -> bool {
    if metadata.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Scans every file below `dir` except the [`SECRET_FILES`] at its top for `code`
/// in each of its forms. Links are not followed. A file whose name holds the code
/// is reported without its name.
pub fn scan_for_code(dir: &Path, code: &str) -> Result<CodeScan> {
    if !valid_join_code(code) {
        return Err(Error::new("SECRET_FILE", "Not a join code"));
    }
    let forms = code_forms(code);
    let mut found = vec![];
    let mut stack: Vec<(PathBuf, String, usize)> = vec![(dir.to_owned(), String::new(), 0)];
    let mut visited = 0usize;
    while let Some((folder, prefix, depth)) = stack.pop() {
        let mut entries: Vec<_> = fs::read_dir(&folder)?.collect::<std::io::Result<_>>()?;
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            visited += 1;
            if visited > MAX_SCAN_ENTRIES {
                return Err(Error::new(
                    "SECRET_FILE",
                    format!("The session folder has more than {MAX_SCAN_ENTRIES} entries"),
                ));
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if depth == 0 && SECRET_FILES.contains(&name.as_str()) {
                continue;
            }
            let rel = format!("{prefix}{name}");
            let shown = if holds(rel.as_bytes(), &forms) {
                "<a file named with the code>".to_owned()
            } else {
                rel.clone()
            };
            let metadata = fs::symlink_metadata(entry.path())?;
            if is_link(&metadata) {
                if shown != rel {
                    found.push(shown);
                }
                continue;
            }
            if metadata.is_dir() {
                if shown != rel {
                    found.push(shown);
                }
                if depth + 1 > MAX_SCAN_DEPTH {
                    return Err(Error::new(
                        "SECRET_FILE",
                        "The session folder nests too deeply to scan",
                    ));
                }
                stack.push((entry.path(), format!("{rel}/"), depth + 1));
            } else if shown != rel || file_holds(&entry.path(), &forms)? {
                found.push(shown);
            }
        }
    }
    found.sort();
    found.dedup();
    Ok(if found.is_empty() {
        CodeScan::Clean
    } else {
        CodeScan::Found(found)
    })
}

/// Deletes the [`SECRET_FILES`] at the top of `dir`. Absent files are fine; the
/// error names the files that could not be removed.
pub fn remove_secrets(dir: &Path) -> Result<()> {
    let mut left = vec![];
    for name in SECRET_FILES {
        let path = dir.join(name);
        match fs::symlink_metadata(&path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => left.push(name),
            Ok(metadata) if metadata.is_dir() && !is_link(&metadata) => left.push(name),
            Ok(_) => {
                let mut attempt = 0;
                loop {
                    match fs::remove_file(&path) {
                        Ok(()) => break,
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => break,
                        // Sharing violations while a process still closes the file.
                        Err(error)
                            if attempt < 20
                                && matches!(error.raw_os_error(), Some(5 | 32 | 33)) =>
                        {
                            attempt += 1;
                            std::thread::sleep(std::time::Duration::from_millis(25));
                        }
                        Err(_) => {
                            left.push(name);
                            break;
                        }
                    }
                }
            }
        }
    }
    if left.is_empty() {
        Ok(())
    } else {
        Err(Error::new(
            "SECRET_FILE",
            format!("Could not remove {}", left.join(", ")),
        ))
    }
}

/// Reads a join code file: at most 64 bytes, a canonical code (surrounding white
/// space ignored, as BO2Rust reads it). The error never shows the content.
pub fn read_join_code(path: &Path) -> Result<String> {
    let refuse = || {
        Error::new(
            "SECRET_FILE",
            format!("{JOIN_CODE_FILE} is missing or does not hold a canonical join code"),
        )
    };
    let metadata = fs::symlink_metadata(path).map_err(|_| refuse())?;
    if is_link(&metadata) || !metadata.is_file() {
        return Err(refuse());
    }
    let mut bytes = vec![];
    fs::File::open(path)
        .map_err(|_| refuse())?
        .take(65)
        .read_to_end(&mut bytes)
        .map_err(|_| refuse())?;
    let code = std::str::from_utf8(&bytes)
        .ok()
        .filter(|_| bytes.len() <= 64)
        .map(str::trim)
        .filter(|code| valid_join_code(code))
        .ok_or_else(refuse)?;
    Ok(code.to_owned())
}

/// Creates `path` new (never replacing anything), readable and writable by the
/// current user alone, then writes `bytes` and flushes. On Windows: a protected DACL
/// holding one full-access entry for the user's SID. On Unix: mode `0600`.
pub fn create_user_only(path: &Path, bytes: &[u8]) -> Result<()> {
    #[cfg(windows)]
    {
        win::create_user_only(path, bytes)
    }
    #[cfg(unix)]
    {
        unix::create_user_only(path, bytes)
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = (path, bytes);
        Err(Error::new(
            "UNSUPPORTED_PLATFORM",
            "User-only secret files need Windows ACLs or Unix modes",
        ))
    }
}

/// Checks that `path` is user-only. On Windows: its DACL is protected and holds
/// exactly one entry, full access for the user's SID. On Unix: a regular file owned
/// by the effective user with no group or other permission bits.
pub fn check_user_only(path: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        win::check_user_only(path)
    }
    #[cfg(unix)]
    {
        unix::check_user_only(path)
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = path;
        Err(Error::new(
            "UNSUPPORTED_PLATFORM",
            "User-only secret files need Windows ACLs or Unix modes",
        ))
    }
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::{
        io::Write,
        os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    };

    fn shown_name(path: &Path) -> std::borrow::Cow<'_, str> {
        path.file_name().unwrap_or_default().to_string_lossy()
    }

    pub(super) fn create_user_only(path: &Path, bytes: &[u8]) -> Result<()> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path)
            .map_err(|error| {
                if error.kind() == std::io::ErrorKind::AlreadyExists {
                    Error::new(
                        "SECRET_FILE",
                        format!(
                            "{} already exists; secret files are only created new",
                            shown_name(path)
                        ),
                    )
                } else {
                    error.into()
                }
            })?;
        // The umask can only remove bits; this makes the mode exact.
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    }

    pub(super) fn check_user_only(path: &Path) -> Result<()> {
        let unsafe_file = |why: String| {
            Error::new(
                "SECRET_UNSAFE",
                format!("{} is not user-only: {why}", shown_name(path)),
            )
        };
        let metadata = fs::symlink_metadata(path)
            .map_err(|_| Error::new("SECRET_FILE", "Cannot read the file's security"))?;
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err(unsafe_file("it is not a regular file".into()));
        }
        // SAFETY: geteuid has no preconditions and cannot fail.
        if metadata.uid() != unsafe { libc::geteuid() } {
            return Err(unsafe_file("its owner is not the current user".into()));
        }
        if metadata.mode() & 0o077 != 0 {
            return Err(unsafe_file(format!(
                "its mode is {:03o}",
                metadata.mode() & 0o777
            )));
        }
        Ok(())
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::{
        ffi::c_void,
        io::Write,
        mem::size_of,
        os::windows::{ffi::OsStrExt, io::FromRawHandle},
    };
    use windows::{
        Win32::{
            Foundation::{BOOL, CloseHandle, ERROR_FILE_EXISTS, HANDLE},
            Security::{
                ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, ACL_REVISION, ACL_SIZE_INFORMATION,
                AclSizeInformation, AddAccessAllowedAce, DACL_SECURITY_INFORMATION, EqualSid,
                GetAce, GetAclInformation, GetFileSecurityW, GetLengthSid,
                GetSecurityDescriptorControl, GetSecurityDescriptorDacl, GetTokenInformation,
                InitializeAcl, InitializeSecurityDescriptor, PSECURITY_DESCRIPTOR, PSID,
                SE_DACL_PROTECTED, SECURITY_ATTRIBUTES, SECURITY_DESCRIPTOR,
                SetSecurityDescriptorControl, SetSecurityDescriptorDacl, TOKEN_QUERY, TOKEN_USER,
                TokenUser,
            },
            Storage::FileSystem::{
                CREATE_NEW, CreateFileW, FILE_ALL_ACCESS, FILE_ATTRIBUTE_NORMAL,
                FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_WRITE, FILE_SHARE_NONE,
            },
            System::Threading::{GetCurrentProcess, OpenProcessToken},
        },
        core::PCWSTR,
    };

    /// `ACCESS_ALLOWED_ACE_TYPE` and `SECURITY_DESCRIPTOR_REVISION` (winnt.h); the
    /// `windows` feature that names them is not enabled.
    const ACCESS_ALLOWED_ACE_TYPE: u8 = 0;
    const SECURITY_DESCRIPTOR_REVISION: u32 = 1;

    fn api(error: windows::core::Error) -> Error {
        Error::new("SECRET_FILE", error.to_string())
    }

    fn wide(path: &Path) -> Result<Vec<u16>> {
        let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
        if wide.contains(&0) {
            return Err(Error::new("PATH_ESCAPE", "NUL in a secret file path"));
        }
        wide.push(0);
        Ok(wide)
    }

    /// The current process token's `TOKEN_USER`, in aligned storage.
    struct User(Vec<u64>);
    impl User {
        fn current() -> Result<Self> {
            let mut token = HANDLE::default();
            unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }
                .map_err(api)?;
            struct Token(HANDLE);
            impl Drop for Token {
                fn drop(&mut self) {
                    unsafe {
                        let _ = CloseHandle(self.0);
                    }
                }
            }
            let token = Token(token);
            let mut length = 0u32;
            // The first call only reports the size.
            let _ = unsafe { GetTokenInformation(token.0, TokenUser, None, 0, &mut length) };
            if (length as usize) < size_of::<TOKEN_USER>() {
                return Err(Error::new("SECRET_FILE", "No token user"));
            }
            let mut buffer = vec![0u64; (length as usize).div_ceil(8)];
            unsafe {
                GetTokenInformation(
                    token.0,
                    TokenUser,
                    Some(buffer.as_mut_ptr().cast()),
                    length,
                    &mut length,
                )
            }
            .map_err(api)?;
            Ok(Self(buffer))
        }
        fn sid(&self) -> PSID {
            // SAFETY: the buffer holds a TOKEN_USER filled by GetTokenInformation;
            // its SID points into the same buffer, which outlives every use.
            unsafe { (*(self.0.as_ptr() as *const TOKEN_USER)).User.Sid }
        }
    }

    pub(super) fn create_user_only(path: &Path, bytes: &[u8]) -> Result<()> {
        let user = User::current()?;
        let sid = user.sid();
        let sid_len = unsafe { GetLengthSid(sid) } as usize;
        // ACL header, one ACCESS_ALLOWED_ACE whose SidStart is the SID's first DWORD.
        let acl_len =
            (size_of::<ACL>() + size_of::<ACCESS_ALLOWED_ACE>() - size_of::<u32>() + sid_len + 3)
                & !3;
        let mut acl_buffer = vec![0u64; acl_len.div_ceil(8)];
        let acl = acl_buffer.as_mut_ptr() as *mut ACL;
        unsafe { InitializeAcl(acl, acl_len as u32, ACL_REVISION) }.map_err(api)?;
        unsafe { AddAccessAllowedAce(acl, ACL_REVISION, FILE_ALL_ACCESS.0, sid) }.map_err(api)?;
        let mut descriptor = SECURITY_DESCRIPTOR::default();
        let pointer = PSECURITY_DESCRIPTOR((&mut descriptor as *mut SECURITY_DESCRIPTOR).cast());
        unsafe { InitializeSecurityDescriptor(pointer, SECURITY_DESCRIPTOR_REVISION) }
            .map_err(api)?;
        unsafe { SetSecurityDescriptorDacl(pointer, true, Some(acl), false) }.map_err(api)?;
        // Protected: no entry is inherited from the session folder.
        unsafe { SetSecurityDescriptorControl(pointer, SE_DACL_PROTECTED, SE_DACL_PROTECTED) }
            .map_err(api)?;
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: pointer.0,
            bInheritHandle: false.into(),
        };
        let name = wide(path)?;
        let handle = unsafe {
            CreateFileW(
                PCWSTR(name.as_ptr()),
                FILE_GENERIC_WRITE.0,
                FILE_SHARE_NONE,
                Some(&attributes),
                CREATE_NEW,
                FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OPEN_REPARSE_POINT,
                None,
            )
        }
        .map_err(|error| {
            if error.code() == windows::core::HRESULT::from_win32(ERROR_FILE_EXISTS.0) {
                Error::new(
                    "SECRET_FILE",
                    format!(
                        "{} already exists; secret files are only created new",
                        path.file_name().unwrap_or_default().to_string_lossy()
                    ),
                )
            } else {
                api(error)
            }
        })?;
        drop(acl_buffer);
        // SAFETY: CreateFileW returned a new, owned file handle.
        let mut file = unsafe { fs::File::from_raw_handle(handle.0) };
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    }

    pub(super) fn check_user_only(path: &Path) -> Result<()> {
        let unsafe_file = |why: &str| {
            Error::new(
                "SECRET_UNSAFE",
                format!(
                    "{} is not user-only: {why}",
                    path.file_name().unwrap_or_default().to_string_lossy()
                ),
            )
        };
        let name = wide(path)?;
        let mut needed = 0u32;
        // The first call only reports the size.
        let _ = unsafe {
            GetFileSecurityW(
                PCWSTR(name.as_ptr()),
                DACL_SECURITY_INFORMATION.0,
                PSECURITY_DESCRIPTOR(std::ptr::null_mut()),
                0,
                &mut needed,
            )
        };
        if needed == 0 {
            return Err(Error::new("SECRET_FILE", "Cannot read the file's security"));
        }
        let mut buffer = vec![0u64; (needed as usize).div_ceil(8)];
        let descriptor = PSECURITY_DESCRIPTOR(buffer.as_mut_ptr().cast());
        if !unsafe {
            GetFileSecurityW(
                PCWSTR(name.as_ptr()),
                DACL_SECURITY_INFORMATION.0,
                descriptor,
                needed,
                &mut needed,
            )
        }
        .as_bool()
        {
            return Err(Error::new("SECRET_FILE", "Cannot read the file's security"));
        }
        let mut control = 0u16;
        let mut revision = 0u32;
        unsafe { GetSecurityDescriptorControl(descriptor, &mut control, &mut revision) }
            .map_err(api)?;
        if control & SE_DACL_PROTECTED.0 == 0 {
            return Err(unsafe_file("its DACL inherits entries"));
        }
        let mut present = BOOL(0);
        let mut defaulted = BOOL(0);
        let mut acl: *mut ACL = std::ptr::null_mut();
        unsafe { GetSecurityDescriptorDacl(descriptor, &mut present, &mut acl, &mut defaulted) }
            .map_err(api)?;
        if !present.as_bool() || acl.is_null() {
            return Err(unsafe_file("it has no DACL"));
        }
        let mut info = ACL_SIZE_INFORMATION::default();
        unsafe {
            GetAclInformation(
                acl,
                (&mut info as *mut ACL_SIZE_INFORMATION).cast(),
                size_of::<ACL_SIZE_INFORMATION>() as u32,
                AclSizeInformation,
            )
        }
        .map_err(api)?;
        if info.AceCount != 1 {
            return Err(unsafe_file(&format!(
                "its DACL has {} entries",
                info.AceCount
            )));
        }
        let mut ace: *mut c_void = std::ptr::null_mut();
        unsafe { GetAce(acl, 0, &mut ace) }.map_err(api)?;
        // SAFETY: GetAce returned a pointer to the ACL's only entry inside `buffer`.
        let header = unsafe { *(ace as *const ACE_HEADER) };
        if header.AceType != ACCESS_ALLOWED_ACE_TYPE {
            return Err(unsafe_file("its entry does not allow access"));
        }
        let allowed = ace as *const ACCESS_ALLOWED_ACE;
        if unsafe { (*allowed).Mask } != FILE_ALL_ACCESS.0 {
            return Err(unsafe_file("its entry is not full access"));
        }
        let sid = PSID(unsafe { std::ptr::addr_of!((*allowed).SidStart) } as *mut c_void);
        let user = User::current()?;
        if unsafe { EqualSid(sid, user.sid()) }.is_err() {
            return Err(unsafe_file("its entry is not the current user"));
        }
        drop(buffer);
        Ok(())
    }
}
