//! Signature facts (docs/design/verification-and-tips.md 2.1.1, rows TV12 and
//! HX16; ADR 0015).
//!
//! A fact names a check and its result. It is never a verdict: it never raises
//! a level, never stands in for the player's per-hash approval and never skips
//! the blocklist. Nothing here contacts a network.
//!
//! - Authenticode (TV12): on Windows, `WinVerifyTrust` is asked about the
//!   embedded signature of a PE file on disk, through the same handle whose
//!   bytes were hashed, with revocation off and URL retrieval limited to the
//!   local cache. Catalog signatures are not looked up. Other platforms report
//!   `not-checked`/`other-platform`.
//! - Source (HX16): whether the pinned commit object carries a signature
//!   header. It is read from the git objects already in the player's checkout
//!   and never checked against a key: no manifest pins one, so no fact can say
//!   the signature was checked.
//!
//! The mapping from Windows' answer to a fact, the escaping of names and the
//! commit parser are pure functions compiled on every platform.
use crate::inspect::{self, Format, Reason, Report};
use crate::util::valid_hash;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Shape of a stored [`SignatureFact`] and [`SourceSignatureFact`].
pub const FACT_SCHEMA_VERSION: u32 = 1;
/// A signer or issuer name is cut to this many escaped bytes.
pub const MAX_NAME_BYTES: usize = 256;
/// A stored fact is compact JSON of at most this many bytes.
pub const MAX_FACT_BYTES: usize = 16 * 1024;

// ---------------------------------------------------------------------------
// Authenticode (TV12)

/// The one check a [`SignatureFact`] names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SignatureCheck {
    Authenticode,
}

/// What Windows said about the embedded signature. Closed set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AuthenticodeResult {
    /// `WinVerifyTrust` returned 0 for the embedded signature, offline.
    SignedValid,
    /// An embedded signature that Windows did not accept offline: a changed
    /// file, a chain to no root on this PC, an expired certificate and so on.
    /// `status` holds Windows' code. It is not proof of tampering.
    SignedInvalid,
    /// `TRUST_E_NOSIGNATURE`: no embedded signature. A file signed only
    /// through a Windows catalog gives this too, because catalogs are not
    /// looked up.
    NoEmbeddedSignature,
    /// Nothing was asked; `reason` says why.
    NotChecked,
}

impl AuthenticodeResult {
    pub const ALL: [Self; 4] = [
        Self::SignedValid,
        Self::SignedInvalid,
        Self::NoEmbeddedSignature,
        Self::NotChecked,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::SignedValid => "signed-valid",
            Self::SignedInvalid => "signed-invalid",
            Self::NoEmbeddedSignature => "no-embedded-signature",
            Self::NotChecked => "not-checked",
        }
    }
}

/// Why a file's signature was not checked. Closed set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NotCheckedReason {
    /// The report's format is not `pe`.
    NotPe,
    /// The bytes were read from inside an archive, not from a file on disk.
    InsideArchive,
    /// Over the size cap of its file kind: nothing was read.
    TooLarge,
    /// Authenticode is asked only on Windows.
    OtherPlatform,
    /// The file could not be opened again, its bytes no longer had the
    /// recorded hash, or Windows could not run the check (`status` when known).
    Error,
}

impl NotCheckedReason {
    pub const ALL: [Self; 5] = [
        Self::NotPe,
        Self::InsideArchive,
        Self::TooLarge,
        Self::OtherPlatform,
        Self::Error,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::NotPe => "not-pe",
            Self::InsideArchive => "inside-archive",
            Self::TooLarge => "too-large",
            Self::OtherPlatform => "other-platform",
            Self::Error => "error",
        }
    }

    pub fn text(self) -> &'static str {
        match self {
            Self::NotPe => "the file is not a Windows program file",
            Self::InsideArchive => "the file was read from inside an archive",
            Self::TooLarge => "the file is over the size limit",
            Self::OtherPlatform => "not checked on this platform",
            Self::Error => "Windows could not check it",
        }
    }
}

/// A lookup nosblox never makes. It is in every fact so the record itself
/// says so.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NotLookedUp {
    NotChecked,
}

/// One Authenticode fact about one file. Strings from the file (`signer`,
/// `issuer`) are escaped as report strings are (`inspect::escape`) and cut to
/// [`MAX_NAME_BYTES`]: display data only, never a path, a key or a command.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignatureFact {
    pub schema_version: u32,
    pub sha256: String,
    pub check: SignatureCheck,
    pub result: AuthenticodeResult,
    /// Set exactly when `result` is `not-checked`.
    pub reason: Option<NotCheckedReason>,
    /// `0x` and eight lower-case hex digits: always for `signed-invalid`,
    /// sometimes for `not-checked`/`error`, never otherwise.
    pub status: Option<String>,
    /// Leaf certificate subject (simple display name); `signed-valid` only.
    pub signer: Option<String>,
    /// Leaf certificate issuer (simple display name); `signed-valid` only.
    pub issuer: Option<String>,
    /// `unix:<seconds>`: the time Windows checked the signature as of, given
    /// only when the signature has a timestamp countersignature.
    pub timestamp: Option<String>,
    /// Revocation is never checked: no network.
    pub revocation: NotLookedUp,
    /// Windows catalog signatures are never looked up.
    pub catalog: NotLookedUp,
}

// The fixed texts of a fact. A fact names a check; none is a verdict.
pub const SIGNED_VALID_BEFORE: &str =
    "Windows accepted the embedded Authenticode signature, checked offline. Signed by ";
pub const NO_SIGNER_NAME: &str = "a signer whose name could not be read";
pub const ISSUED_BY: &str = ", certificate issued by ";
pub const TIMESTAMP: &str = ", timestamp ";
pub const SIGNED_INVALID_BEFORE: &str =
    "Has an embedded Authenticode signature that Windows did not accept, checked offline (";
pub const SIGNED_INVALID_AFTER: &str = ").";
pub const REVOCATION_NOT_CHECKED: &str = "Revocation was not checked.";
pub const SIGNER_ONLY: &str = "A signature says who signed the file, not what it does.";
pub const NO_EMBEDDED: &str = "No embedded signature. Windows catalog signatures are not checked.";
pub const NOT_CHECKED_BEFORE: &str = "Not checked: ";

impl SignatureFact {
    fn new(sha256: &str, result: AuthenticodeResult) -> Self {
        Self {
            schema_version: FACT_SCHEMA_VERSION,
            sha256: sha256.to_owned(),
            check: SignatureCheck::Authenticode,
            result,
            reason: None,
            status: None,
            signer: None,
            issuer: None,
            timestamp: None,
            revocation: NotLookedUp::NotChecked,
            catalog: NotLookedUp::NotChecked,
        }
    }

    pub fn not_checked(sha256: &str, reason: NotCheckedReason) -> Self {
        let mut fact = Self::new(sha256, AuthenticodeResult::NotChecked);
        fact.reason = Some(reason);
        fact
    }

    /// The consistency rules a stored fact must meet to be used.
    pub fn is_well_formed(&self) -> bool {
        let names = |value: &Option<String>| {
            value
                .as_deref()
                .is_none_or(|text| text.len() <= MAX_NAME_BYTES && is_escaped_text(text))
        };
        let only_valid = self.result == AuthenticodeResult::SignedValid
            || (self.signer.is_none() && self.issuer.is_none() && self.timestamp.is_none());
        let status_rule = match self.result {
            AuthenticodeResult::SignedInvalid => self.status.is_some(),
            AuthenticodeResult::NotChecked => {
                self.status.is_none() || self.reason == Some(NotCheckedReason::Error)
            }
            _ => self.status.is_none(),
        };
        self.schema_version == FACT_SCHEMA_VERSION
            && valid_hash(&self.sha256)
            && (self.reason.is_some() == (self.result == AuthenticodeResult::NotChecked))
            && self.status.as_deref().is_none_or(is_status)
            && status_rule
            && only_valid
            && names(&self.signer)
            && names(&self.issuer)
            && self.timestamp.as_deref().is_none_or(is_unix_time)
    }

    /// The one line shown for this fact. Only `signer` and `issuer` come from
    /// the file, already escaped.
    pub fn text(&self) -> String {
        match self.result {
            AuthenticodeResult::SignedValid => {
                let mut text = String::from(SIGNED_VALID_BEFORE);
                text.push_str(self.signer.as_deref().unwrap_or(NO_SIGNER_NAME));
                if let Some(issuer) = &self.issuer {
                    text.push_str(ISSUED_BY);
                    text.push_str(issuer);
                }
                if let Some(timestamp) = &self.timestamp {
                    text.push_str(TIMESTAMP);
                    text.push_str(timestamp);
                }
                text.push_str(". ");
                text.push_str(REVOCATION_NOT_CHECKED);
                text.push(' ');
                text.push_str(SIGNER_ONLY);
                text
            }
            AuthenticodeResult::SignedInvalid => format!(
                "{SIGNED_INVALID_BEFORE}{}{SIGNED_INVALID_AFTER} {REVOCATION_NOT_CHECKED}",
                self.status.as_deref().unwrap_or("0x00000000")
            ),
            AuthenticodeResult::NoEmbeddedSignature => NO_EMBEDDED.to_owned(),
            AuthenticodeResult::NotChecked => {
                let reason = self.reason.unwrap_or(NotCheckedReason::Error);
                match &self.status {
                    Some(status) => format!("{NOT_CHECKED_BEFORE}{} ({status}).", reason.text()),
                    None => format!("{NOT_CHECKED_BEFORE}{}.", reason.text()),
                }
            }
        }
    }
}

/// Every fixed text of a fact, for the wording check (VA17).
pub fn fixed_texts() -> Vec<&'static str> {
    let mut texts = vec![
        SIGNED_VALID_BEFORE,
        NO_SIGNER_NAME,
        ISSUED_BY,
        TIMESTAMP,
        SIGNED_INVALID_BEFORE,
        SIGNED_INVALID_AFTER,
        REVOCATION_NOT_CHECKED,
        SIGNER_ONLY,
        NO_EMBEDDED,
        NOT_CHECKED_BEFORE,
        COMMIT_PRESENT_BEFORE,
        COMMIT_PRESENT_AFTER,
        COMMIT_NONE,
        COMMIT_NOT_READ,
        TAG_NOT_NAMED,
        TAG_PRESENT_BEFORE,
        TAG_NONE,
        TAG_NOT_READ,
        SOURCE_NOT_RECORDED,
    ];
    texts.extend(NotCheckedReason::ALL.map(NotCheckedReason::text));
    texts.extend(SignatureFormat::ALL.map(SignatureFormat::text));
    texts
}

fn is_status(text: &str) -> bool {
    text.len() == 10
        && text.starts_with("0x")
        && text[2..]
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn is_unix_time(text: &str) -> bool {
    text.strip_prefix("unix:").is_some_and(|digits| {
        !digits.is_empty() && digits.len() <= 20 && digits.bytes().all(|b| b.is_ascii_digit())
    })
}

/// True for text in the escaped form of `inspect::escape`: printable ASCII,
/// and a backslash only as the start of `\xNN` with lower-case hex.
pub fn is_escaped_text(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        let byte = bytes[at];
        if !(0x20..=0x7e).contains(&byte) {
            return false;
        }
        if byte == b'\\' {
            let escape = bytes.get(at + 1..at + 4);
            let well_formed = escape.is_some_and(|rest| {
                rest[0] == b'x'
                    && rest[1..]
                        .iter()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b))
            });
            if !well_formed {
                return false;
            }
            at += 4;
        } else {
            at += 1;
        }
    }
    true
}

/// A name taken from a certificate: escaped like every report string and cut
/// to [`MAX_NAME_BYTES`] at an escape boundary. `None` for an empty name.
pub fn name_text(raw: &str) -> Option<String> {
    let text = inspect::escape_bounded(raw.as_bytes(), MAX_NAME_BYTES);
    (!text.is_empty()).then_some(text)
}

/// What one `WinVerifyTrust` call returned, before it becomes a fact. The
/// names are the raw text Windows gave; [`classify`] escapes and bounds them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// The `LONG` returned by `WinVerifyTrust`.
    pub status: i32,
    pub signer: Option<String>,
    pub issuer: Option<String>,
    /// Seconds since 1970, only when a timestamp countersignature is present.
    pub timestamp: Option<u64>,
}

pub const TRUST_E_NOSIGNATURE: u32 = 0x800B_0100;
/// Trust and crypto answers that mean the check itself did not run, not that a
/// signature was refused: an unknown provider, action or subject form, a
/// system or file error. Every answer outside the trust (0x800B) and crypto
/// (0x8009) ranges, a Win32 error (0x8007) among them, is such an error too.
pub const CHECK_ERRORS: [u32; 5] = [
    0x800B_0001, // TRUST_E_PROVIDER_UNKNOWN
    0x800B_0002, // TRUST_E_ACTION_UNKNOWN
    0x800B_0003, // TRUST_E_SUBJECT_FORM_UNKNOWN
    0x8009_6001, // TRUST_E_SYSTEM_ERROR
    0x8009_2003, // CRYPT_E_FILE_ERROR
];

fn status_text(status: u32) -> String {
    format!("0x{status:08x}")
}

/// The fact for one answer of Windows. Names and the timestamp are kept for
/// `signed-valid` only: for a signature Windows did not accept, the names are
/// whatever the file says and are not shown.
pub fn classify(sha256: &str, outcome: &Outcome) -> SignatureFact {
    let status = outcome.status as u32;
    if status == 0 {
        let mut fact = SignatureFact::new(sha256, AuthenticodeResult::SignedValid);
        fact.signer = outcome.signer.as_deref().and_then(name_text);
        fact.issuer = outcome.issuer.as_deref().and_then(name_text);
        fact.timestamp = outcome.timestamp.map(|seconds| format!("unix:{seconds}"));
        return fact;
    }
    if status == TRUST_E_NOSIGNATURE {
        return SignatureFact::new(sha256, AuthenticodeResult::NoEmbeddedSignature);
    }
    // Only the trust (0x800B) and crypto (0x8009) answers speak about a
    // signature; anything else, a Win32 error among them, means the check did
    // not run.
    let about_a_signature = matches!(status & 0xFFFF_0000, 0x800B_0000 | 0x8009_0000);
    if CHECK_ERRORS.contains(&status) || !about_a_signature {
        let mut fact = SignatureFact::not_checked(sha256, NotCheckedReason::Error);
        fact.status = Some(status_text(status));
        return fact;
    }
    let mut fact = SignatureFact::new(sha256, AuthenticodeResult::SignedInvalid);
    fact.status = Some(status_text(status));
    fact
}

/// Where the bytes of a report came from.
#[derive(Clone, Copy, Debug)]
pub enum Origin<'a> {
    /// `root/rel` on disk, whose bytes were read and hash-checked.
    File {
        root: &'a Path,
        rel: &'a str,
        cap: u64,
    },
    /// Bytes decoded from an archive in memory.
    Member,
}

/// The Authenticode fact of the file a report describes. Only a `pe` file
/// read from disk is checked, and only on Windows; the check opens the file
/// again and hashes it through the handle Windows reads.
pub fn authenticode(report: &Report, origin: Origin<'_>) -> SignatureFact {
    if report.reason == Some(Reason::TooLarge) {
        return SignatureFact::not_checked(&report.sha256, NotCheckedReason::TooLarge);
    }
    if report.format != Format::Pe {
        return SignatureFact::not_checked(&report.sha256, NotCheckedReason::NotPe);
    }
    match origin {
        Origin::Member => {
            SignatureFact::not_checked(&report.sha256, NotCheckedReason::InsideArchive)
        }
        Origin::File { root, rel, cap } => platform::check_file(root, rel, &report.sha256, cap),
    }
}

/// The fact every platform without Authenticode reports.
pub fn other_platform(sha256: &str) -> SignatureFact {
    SignatureFact::not_checked(sha256, NotCheckedReason::OtherPlatform)
}

#[cfg(not(windows))]
mod platform {
    use super::SignatureFact;
    use std::path::Path;

    pub(super) fn check_file(_root: &Path, _rel: &str, sha256: &str, _cap: u64) -> SignatureFact {
        super::other_platform(sha256)
    }
}

#[cfg(windows)]
pub use platform::{TrustFlags, trust_flags};

#[cfg(windows)]
mod platform {
    use super::{NotCheckedReason, Outcome, SignatureFact, classify};
    use crate::util;
    use std::fs::OpenOptions;
    use std::io::{Read, Seek, SeekFrom};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use std::os::windows::io::AsRawHandle;
    use std::path::Path;
    use windows::Win32::Foundation::{BOOL, FILETIME, HANDLE, HWND};
    use windows::Win32::Security::Cryptography::{
        CERT_CONTEXT, CERT_NAME_ISSUER_FLAG, CERT_NAME_SIMPLE_DISPLAY_TYPE, CertGetNameStringW,
    };
    use windows::Win32::Security::WinTrust::{
        WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO,
        WTD_CACHE_ONLY_URL_RETRIEVAL, WTD_CHOICE_FILE, WTD_REVOCATION_CHECK_NONE, WTD_REVOKE_NONE,
        WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE, WTD_UICONTEXT_EXECUTE,
        WTHelperGetProvSignerFromChain, WTHelperProvDataFromStateData, WinVerifyTrust,
    };
    use windows::core::PCWSTR;

    const FILE_SHARE_READ: u32 = 0x1;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    /// A certificate name longer than this many UTF-16 units is not read.
    const MAX_NAME_UNITS: u32 = 16_384;
    /// 100 ns intervals from 1601-01-01 to 1970-01-01.
    const UNIX_EPOCH_AS_FILETIME: u64 = 116_444_736_000_000_000;

    /// The flag values every call passes, as plain numbers, so a test can read
    /// them (ADR 0015, "No network").
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct TrustFlags {
        pub ui_choice: u32,
        pub revocation_checks: u32,
        pub union_choice: u32,
        pub state_action: u32,
        pub provider_flags: u32,
        pub ui_context: u32,
    }

    /// The flags of [`trust_data`], read back from a built structure.
    pub fn trust_flags() -> TrustFlags {
        let mut info = WINTRUST_FILE_INFO::default();
        let data = trust_data(&mut info);
        TrustFlags {
            ui_choice: data.dwUIChoice.0,
            revocation_checks: data.fdwRevocationChecks.0,
            union_choice: data.dwUnionChoice.0,
            state_action: data.dwStateAction.0,
            provider_flags: data.dwProvFlags.0,
            ui_context: data.dwUIContext.0,
        }
    }

    /// The one `WINTRUST_DATA` nosblox builds: no UI, no revocation check, URL
    /// retrieval from the local cache only, the embedded signature of one file
    /// (no catalog), and a state handle that is always closed.
    fn trust_data(info: *mut WINTRUST_FILE_INFO) -> WINTRUST_DATA {
        WINTRUST_DATA {
            cbStruct: std::mem::size_of::<WINTRUST_DATA>() as u32,
            dwUIChoice: WTD_UI_NONE,
            fdwRevocationChecks: WTD_REVOKE_NONE,
            dwUnionChoice: WTD_CHOICE_FILE,
            Anonymous: WINTRUST_DATA_0 { pFile: info },
            dwStateAction: WTD_STATEACTION_VERIFY,
            dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL | WTD_REVOCATION_CHECK_NONE,
            dwUIContext: WTD_UICONTEXT_EXECUTE,
            ..Default::default()
        }
    }

    pub(super) fn check_file(root: &Path, rel: &str, sha256: &str, cap: u64) -> SignatureFact {
        let error = || SignatureFact::not_checked(sha256, NotCheckedReason::Error);
        let Ok(path) = util::safe_join(root, rel) else {
            return error();
        };
        if util::reject_link(&path).is_err() {
            return error();
        }
        // Writers are refused while the handle is open, so the bytes Windows
        // reads through it are the bytes hashed here.
        let Ok(mut file) = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&path)
        else {
            return error();
        };
        let Ok(metadata) = file.metadata() else {
            return error();
        };
        if !metadata.is_file() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return error();
        }
        if metadata.len() > cap {
            return SignatureFact::not_checked(sha256, NotCheckedReason::TooLarge);
        }
        let mut bytes = Vec::new();
        if (&mut file)
            .take(cap.saturating_add(1))
            .read_to_end(&mut bytes)
            .is_err()
            || bytes.len() as u64 > cap
            || util::sha256(&bytes) != sha256
        {
            return error();
        }
        drop(bytes);
        if file.seek(SeekFrom::Start(0)).is_err() {
            return error();
        }
        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let outcome = verify(&wide, HANDLE(file.as_raw_handle()));
        classify(sha256, &outcome)
    }

    /// Closes the WinTrust state on every path out of [`verify`].
    struct State<'a> {
        data: &'a mut WINTRUST_DATA,
    }

    impl Drop for State<'_> {
        fn drop(&mut self) {
            self.data.dwStateAction = WTD_STATEACTION_CLOSE;
            let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
            // SAFETY: `data` is the structure the verify call used; its file
            // info and path outlive this guard.
            unsafe {
                WinVerifyTrust(
                    HWND(-1isize as *mut core::ffi::c_void),
                    &mut action,
                    std::ptr::from_mut(self.data).cast(),
                );
            }
        }
    }

    fn verify(path: &[u16], file: HANDLE) -> Outcome {
        let mut info = WINTRUST_FILE_INFO {
            cbStruct: std::mem::size_of::<WINTRUST_FILE_INFO>() as u32,
            pcwszFilePath: PCWSTR(path.as_ptr()),
            hFile: file,
            pgKnownSubject: std::ptr::null_mut(),
        };
        let mut data = trust_data(&mut info);
        let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
        // SAFETY: `data` points at `info`, which points at `path` and the
        // open `file`; all outlive both calls. The invalid window handle and
        // `WTD_UI_NONE` mean no interactive user and no UI.
        let status = unsafe {
            WinVerifyTrust(
                HWND(-1isize as *mut core::ffi::c_void),
                &mut action,
                std::ptr::from_mut(&mut data).cast(),
            )
        };
        let state = State { data: &mut data };
        let mut outcome = Outcome {
            status,
            ..Outcome::default()
        };
        if status == 0 {
            // SAFETY: the state handle stays valid until `state` is dropped.
            unsafe { read_signer(state.data.hWVTStateData, &mut outcome) };
        }
        drop(state);
        outcome
    }

    /// Signer and issuer of the leaf certificate, and the time Windows checked
    /// the signature as of when a timestamp countersignature is present.
    unsafe fn read_signer(state: HANDLE, outcome: &mut Outcome) {
        // SAFETY (whole function): every pointer comes from WinTrust for the
        // live state handle and is checked for null before use.
        unsafe {
            let provider = WTHelperProvDataFromStateData(state);
            if provider.is_null() {
                return;
            }
            let signer = WTHelperGetProvSignerFromChain(provider, 0, BOOL(0), 0);
            if signer.is_null() {
                return;
            }
            let signer = &*signer;
            if signer.csCounterSigners > 0 {
                outcome.timestamp = unix_seconds(signer.sftVerifyAsOf);
            }
            if signer.csCertChain == 0 || signer.pasCertChain.is_null() {
                return;
            }
            let leaf = (*signer.pasCertChain).pCert;
            if leaf.is_null() {
                return;
            }
            outcome.signer = cert_name(leaf, 0);
            outcome.issuer = cert_name(leaf, CERT_NAME_ISSUER_FLAG);
        }
    }

    unsafe fn cert_name(cert: *const CERT_CONTEXT, flags: u32) -> Option<String> {
        // SAFETY: `cert` is a live certificate context from the signer chain.
        unsafe {
            let needed = CertGetNameStringW(cert, CERT_NAME_SIMPLE_DISPLAY_TYPE, flags, None, None);
            if needed <= 1 || needed > MAX_NAME_UNITS {
                return None;
            }
            let mut buffer = vec![0_u16; needed as usize];
            let written = CertGetNameStringW(
                cert,
                CERT_NAME_SIMPLE_DISPLAY_TYPE,
                flags,
                None,
                Some(&mut buffer),
            );
            let end = buffer
                .iter()
                .position(|&unit| unit == 0)
                .unwrap_or(buffer.len())
                .min(written as usize);
            Some(String::from_utf16_lossy(&buffer[..end]))
        }
    }

    fn unix_seconds(time: FILETIME) -> Option<u64> {
        let ticks = (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
        ticks
            .checked_sub(UNIX_EPOCH_AS_FILETIME)
            .map(|since| since / 10_000_000)
    }
}

// ---------------------------------------------------------------------------
// Source signatures (HX16)

/// Whether the pinned commit object carries a signature header. Closed set.
/// There is deliberately no "checked" or "verified" member: a signature can
/// only be checked against a key the manifest pins from an official source,
/// and no manifest field holds one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CommitSignature {
    /// A `gpgsig` or `gpgsig-sha256` header is present. nosblox did not check it.
    PresentNotChecked,
    /// No signature header.
    None,
    /// The commit object could not be read from the checkout.
    NotRead,
}

impl CommitSignature {
    pub const ALL: [Self; 3] = [Self::PresentNotChecked, Self::None, Self::NotRead];

    pub fn id(self) -> &'static str {
        match self {
            Self::PresentNotChecked => "present-not-checked",
            Self::None => "none",
            Self::NotRead => "not-read",
        }
    }
}

/// The armour line of a present signature. Closed set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SignatureFormat {
    Openpgp,
    Ssh,
    X509,
    Unknown,
}

impl SignatureFormat {
    pub const ALL: [Self; 4] = [Self::Openpgp, Self::Ssh, Self::X509, Self::Unknown];

    pub fn text(self) -> &'static str {
        match self {
            Self::Openpgp => "OpenPGP",
            Self::Ssh => "SSH",
            Self::X509 => "X.509",
            Self::Unknown => "of a kind nosblox does not name",
        }
    }

    fn of(first_line: &[u8]) -> Self {
        match first_line.strip_suffix(b"\r").unwrap_or(first_line) {
            b"-----BEGIN PGP SIGNATURE-----" => Self::Openpgp,
            b"-----BEGIN SSH SIGNATURE-----" => Self::Ssh,
            b"-----BEGIN SIGNED MESSAGE-----" => Self::X509,
            _ => Self::Unknown,
        }
    }
}

/// Whether the named source tag carries signature armour. Never a key check.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TagSignature {
    NotNamed,
    PresentNotChecked,
    None,
    NotRead,
}

/// Tag armour formats; other armour makes no claim about its kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TagFormat {
    Openpgp,
    Ssh,
    X509,
    Other,
}

impl TagFormat {
    fn text(self) -> &'static str {
        match self {
            Self::Openpgp => "OpenPGP",
            Self::Ssh => "SSH",
            Self::X509 => "X.509",
            Self::Other => "of a kind nosblox does not name",
        }
    }
}

/// The signing key a signature could be checked against.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PinnedKey {
    /// No manifest pins a key, so nothing is checked.
    NonePinned,
}

/// The source fact of a port built from a pinned commit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceSignatureFact {
    pub schema_version: u32,
    pub rev: String,
    pub commit: CommitSignature,
    /// Set exactly when `commit` is `present-not-checked`.
    pub format: Option<SignatureFormat>,
    pub tag: TagSignature,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag_format: Option<TagFormat>,
    pub key: PinnedKey,
}

pub const COMMIT_PRESENT_BEFORE: &str = "The pinned commit carries a signature (";
pub const COMMIT_PRESENT_AFTER: &str =
    "). nosblox did not check it: no key is pinned to check it against.";
pub const COMMIT_NONE: &str = "The pinned commit carries no signature.";
pub const COMMIT_NOT_READ: &str =
    "The pinned commit could not be read from the checkout, so no signature was looked for.";
pub const TAG_NOT_NAMED: &str = "The manifest names no tag, so no tag signature was looked for.";
pub const TAG_PRESENT_BEFORE: &str = "The named tag carries a signature (";
pub const TAG_NONE: &str =
    "The named tag carries no signature (an unsigned annotated tag or a lightweight tag).";
pub const TAG_NOT_READ: &str =
    "The named tag could not be read from the checkout, so no tag signature was looked for.";
pub const SOURCE_NOT_RECORDED: &str =
    "No source signature fact recorded yet: prepare records it from the checkout.";

/// Bytes of a commit object nosblox reads.
pub const MAX_COMMIT_BYTES: u64 = 1024 * 1024;

fn valid_rev(rev: &str) -> bool {
    rev.len() == 40
        && rev
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl SourceSignatureFact {
    pub fn is_well_formed(&self) -> bool {
        self.schema_version == FACT_SCHEMA_VERSION
            && valid_rev(&self.rev)
            && match (&self.tag_name, self.tag) {
                (None, TagSignature::NotNamed) => self.tag_format.is_none(),
                (Some(name), tag) if tag != TagSignature::NotNamed => {
                    crate::catalog::validate_source_tag(name).is_ok()
                        && !name.contains("UNRESOLVED")
                        && (self.tag_format.is_some() == (tag == TagSignature::PresentNotChecked))
                }
                _ => false,
            }
            && (self.format.is_some() == (self.commit == CommitSignature::PresentNotChecked))
    }

    /// The lines shown for this fact: the commit, then the tag.
    pub fn lines(&self) -> [String; 2] {
        let commit = match self.commit {
            CommitSignature::PresentNotChecked => format!(
                "{COMMIT_PRESENT_BEFORE}{}{COMMIT_PRESENT_AFTER}",
                self.format.unwrap_or(SignatureFormat::Unknown).text()
            ),
            CommitSignature::None => COMMIT_NONE.to_owned(),
            CommitSignature::NotRead => COMMIT_NOT_READ.to_owned(),
        };
        let tag = match self.tag {
            TagSignature::NotNamed => TAG_NOT_NAMED.to_owned(),
            TagSignature::PresentNotChecked => format!(
                "{TAG_PRESENT_BEFORE}{}{COMMIT_PRESENT_AFTER}",
                self.tag_format.unwrap_or(TagFormat::Other).text()
            ),
            TagSignature::None => TAG_NONE.to_owned(),
            TagSignature::NotRead => TAG_NOT_READ.to_owned(),
        };
        [commit, tag]
    }
}

/// The source fact of `rev` from its raw commit object (`git cat-file commit`
/// output), or `not-read` when there is none. Only the header lines before the
/// first empty line are read: a `gpgsig` written in the message is not a
/// signature. A continuation line (starting with a space) is never a header.
pub fn commit_fact(rev: &str, object: Option<&[u8]>) -> SourceSignatureFact {
    let mut fact = SourceSignatureFact {
        schema_version: FACT_SCHEMA_VERSION,
        rev: rev.to_owned(),
        commit: CommitSignature::NotRead,
        format: None,
        tag: TagSignature::NotNamed,
        tag_name: None,
        tag_format: None,
        key: PinnedKey::NonePinned,
    };
    let Some(object) = object.filter(|object| {
        valid_rev(rev) && object.len() as u64 <= MAX_COMMIT_BYTES && object.starts_with(b"tree ")
    }) else {
        return fact;
    };
    fact.commit = CommitSignature::None;
    for line in object.split(|&byte| byte == b'\n') {
        if line.is_empty() || line == b"\r" {
            break;
        }
        if line.starts_with(b" ") {
            continue;
        }
        let (name, value) = match line.iter().position(|&byte| byte == b' ') {
            Some(at) => (&line[..at], &line[at + 1..]),
            None => (line, &line[line.len()..]),
        };
        if name == b"gpgsig" || name == b"gpgsig-sha256" {
            fact.commit = CommitSignature::PresentNotChecked;
            fact.format = Some(SignatureFormat::of(value));
            break;
        }
    }
    fact
}

/// Add a named tag's fact. `None` means unreadable; an empty object denotes a
/// lightweight tag whose peeled commit was checked by `read_tag_object`.
/// Annotated tag signatures are armour lines in the message, not commit headers.
pub fn tag_fact(fact: &mut SourceSignatureFact, name: &str, object: Option<&[u8]>) {
    fact.tag_name = Some(name.to_owned());
    fact.tag = TagSignature::NotRead;
    fact.tag_format = None;
    let Some(object) = object.filter(|bytes| bytes.len() as u64 <= MAX_COMMIT_BYTES) else {
        return;
    };
    if object.is_empty() {
        fact.tag = TagSignature::None;
        return;
    }
    if !object.starts_with(b"object ") {
        return;
    }
    let Some(body) = object
        .windows(2)
        .position(|w| w == b"\n\n")
        .map(|at| &object[at + 2..])
    else {
        return;
    };
    fact.tag = TagSignature::None;
    for line in body.split(|&byte| byte == b'\n') {
        if line.starts_with(b"-----BEGIN ") && line.ends_with(b"-----") {
            fact.tag = TagSignature::PresentNotChecked;
            fact.tag_format = Some(match SignatureFormat::of(line) {
                SignatureFormat::Openpgp => TagFormat::Openpgp,
                SignatureFormat::Ssh => TagFormat::Ssh,
                SignatureFormat::X509 => TagFormat::X509,
                SignatureFormat::Unknown => TagFormat::Other,
            });
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    #[test]
    fn closed_sets_serialise_as_their_id() {
        for result in AuthenticodeResult::ALL {
            assert_eq!(
                serde_json::to_string(&result).unwrap(),
                format!("\"{}\"", result.id())
            );
        }
        for reason in NotCheckedReason::ALL {
            assert_eq!(
                serde_json::to_string(&reason).unwrap(),
                format!("\"{}\"", reason.id())
            );
        }
        for commit in CommitSignature::ALL {
            assert_eq!(
                serde_json::to_string(&commit).unwrap(),
                format!("\"{}\"", commit.id())
            );
        }
    }

    #[test]
    fn every_fact_classify_builds_is_well_formed() {
        for status in [
            0_i32,
            TRUST_E_NOSIGNATURE as i32,
            0x8009_6010_u32 as i32,
            0x800B_0109_u32 as i32,
            0x800B_0003_u32 as i32,
            0x8007_0020_u32 as i32,
            1,
        ] {
            let fact = classify(
                HASH,
                &Outcome {
                    status,
                    signer: Some("A".into()),
                    issuer: Some("B".into()),
                    timestamp: Some(1),
                },
            );
            assert!(fact.is_well_formed(), "{fact:?}");
        }
        for reason in NotCheckedReason::ALL {
            assert!(SignatureFact::not_checked(HASH, reason).is_well_formed());
        }
    }
}
