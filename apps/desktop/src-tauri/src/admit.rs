//! Admission for values that reach the CLI or the Windows shell from outside the
//! host: file and folder paths the player typed or dropped, component ids from the
//! window, and the official page address read from the CLI's component listing.
//! Signer approval addresses are also checked before reaching the shell, and so is
//! the `lightning:` invoice of a tip (the wallet sink, verification-and-tips.md 3.9).
use std::path::PathBuf;
#[cfg(not(windows))]
use std::path::{Component, Path};

/// The manually acquired components. The window can name nothing else.
pub(crate) const COMPONENT_IDS: [&str; 2] = ["skse64", "address-library"];
/// Longest path accepted from the window, in UTF-16 units (the Windows maximum).
#[cfg(any(windows, test))]
const MAX_PATH_UNITS: usize = 32_767;
/// Official Skyrim Special Edition component pages on Nexus Mods.
const NEXUS_PAGE: &str = "https://www.nexusmods.com/skyrimspecialedition/mods/";

pub(crate) fn component_id(id: &str) -> Result<&'static str, String> {
    COMPONENT_IDS
        .into_iter()
        .find(|known| *known == id)
        .ok_or_else(|| "UNKNOWN_COMPONENT: choose a listed component".into())
}

/// `^https://www\.nexusmods\.com/skyrimspecialedition/mods/\d+(\?tab=files)?$`, with ASCII
/// digits only. Checked again at the shell sink, so no other address can be opened.
pub(crate) fn official_page(url: &str) -> Result<&str, String> {
    let mod_id = url
        .strip_prefix(NEXUS_PAGE)
        .map(|rest| rest.strip_suffix("?tab=files").unwrap_or(rest));
    match mod_id {
        Some(id) if !id.is_empty() && id.len() <= 10 && id.bytes().all(|b| b.is_ascii_digit()) => {
            Ok(url)
        }
        _ => Err("PAGE_REFUSED: the listed source page is not an official Nexus Mods Skyrim Special Edition page".into()),
    }
}

pub(crate) fn signer_approval_url(url: &str) -> Result<&str, String> {
    let refused = || "PAGE_REFUSED: Use a secure approval link from your signer app.".to_string();
    if !url.is_ascii()
        || url.len() > 2048
        || url
            .bytes()
            .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
    {
        return Err(refused());
    }
    let rest = url.strip_prefix("https://").ok_or_else(refused)?;
    if rest.split('/').next().unwrap_or_default().contains('@') {
        return Err(refused());
    }
    let parsed = tauri::Url::parse(url).map_err(|_| refused())?;
    if parsed.host_str().is_none_or(str::is_empty)
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || rest
            .split(['/', '?', '#'])
            .next()
            .unwrap_or_default()
            .is_empty()
    {
        return Err(refused());
    }
    Ok(url)
}

/// The wallet handoff scheme (BOLT 11 "lightning:" URI).
const WALLET_SCHEME: &str = "lightning:";
/// Longest invoice the wallet sink takes (verification-and-tips.md 3.6, check 1).
const MAX_INVOICE_CHARS: usize = 4_096;

/// The one answer of the wallet sink when nothing was opened, whatever the reason.
/// A successful call does not prove a wallet opened: QR and Copy stay on screen.
pub(crate) fn wallet_open_failed() -> String {
    "ZAP_OPEN_FAILED: No wallet app opened. Scan the QR code or copy the invoice.".into()
}

/// `lightning:` plus one mainnet invoice and nothing else (3.9): lower-case letters
/// and digits only, `lnbc` followed by a digit (so `lnbcrt…` regtest text is refused),
/// at most 4,096 characters. Checked again at the shell sink on the exact string it
/// runs, so nothing else can be handed to a wallet app.
pub(crate) fn wallet_uri(uri: &str) -> Result<&str, String> {
    let admitted = uri.strip_prefix(WALLET_SCHEME).is_some_and(|invoice| {
        invoice.len() <= MAX_INVOICE_CHARS
            && invoice
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            && invoice
                .strip_prefix("lnbc")
                .and_then(|rest| rest.bytes().next())
                .is_some_and(|b| b.is_ascii_digit())
    });
    if admitted {
        Ok(uri)
    } else {
        Err(wallet_open_failed())
    }
}

/// DOS device names open a device instead of a file in every folder (`C:\Downloads\CON`).
#[cfg(any(windows, test))]
fn device_name(segment: &str) -> bool {
    let stem = segment
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    let numbered = |prefix: &str| {
        stem.strip_prefix(prefix).is_some_and(|rest| {
            let mut chars = rest.chars();
            matches!((chars.next(), chars.next()), (Some(c), None) if c.is_ascii_digit() || "¹²³".contains(c))
        })
    };
    matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || numbered("COM")
        || numbered("LPT")
}

const LOCAL_ONLY: &str = "PATH_REQUIRED: use the full path of the file on this PC, starting with a drive letter such as C:\\. Network shares and device paths are not accepted";

/// A file or folder the player typed or dropped: an absolute path on a drive letter
/// (`C:\…` or `C:/…`). UNC shares, device namespaces (`\\?\`, `\\.\`), drive-relative
/// paths, alternate data streams, `..` segments, control characters and DOS device
/// names are refused. The host only passes the admitted path to the CLI, which
/// checks the file's bytes against the recorded pin.
#[cfg(windows)]
pub(crate) fn local_path(raw: &str) -> Result<PathBuf, String> {
    windows_local_path(raw)
}
#[cfg(not(windows))]
pub(crate) fn local_path(raw: &str) -> Result<PathBuf, String> {
    let path = Path::new(raw);
    if raw.is_empty()
        || raw.chars().any(char::is_control)
        || !path.is_absolute()
        || path.components().any(|c| matches!(c, Component::ParentDir))
    {
        return Err(LOCAL_ONLY.into());
    }
    Ok(path.to_path_buf())
}

#[cfg(any(windows, test))]
pub(crate) fn windows_local_path(raw: &str) -> Result<PathBuf, String> {
    let bytes = raw.as_bytes();
    let drive = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/');
    if !drive
        || raw.encode_utf16().count() > MAX_PATH_UNITS
        || raw.chars().any(char::is_control)
        // A second colon names a stream (file.7z:hidden) or a device.
        || raw[2..].contains(':')
        || raw[3..]
            .split(['\\', '/'])
            .any(|segment| segment == ".." || device_name(segment))
    {
        return Err(LOCAL_ONLY.into());
    }
    Ok(PathBuf::from(raw))
}

/// Opens an admitted official page in the player's default browser with the Shell
/// "open" verb: no command interpreter, no arguments, no working directory.
#[cfg(windows)]
pub(crate) fn open_in_browser(url: &str) -> Result<(), String> {
    shell_open(official_page(url)?.to_string())
}

/// Only a tag explicitly recorded for this canonical package's repository and version.
pub(crate) fn recorded_release_page(
    package: &nosblox_core::catalog::Package,
) -> Result<&str, String> {
    let refused = || "PAGE_UNKNOWN: this package has no matching official release page".to_string();
    let atom = |text: &str| {
        !text.is_empty()
            && text.len() <= 100
            && text != "."
            && text != ".."
            && text
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    };
    let repo = package
        .repo
        .strip_prefix("https://github.com/")
        .ok_or_else(refused)?;
    let (owner, name) = repo.split_once('/').ok_or_else(refused)?;
    if !atom(owner) || !atom(name) || !atom(&package.version) {
        return Err(refused());
    }
    let prefix = format!("{}/releases/tag/", package.repo);
    let mut pages = package.provenance.iter().filter_map(|entry| {
        let tag = entry.source_url.strip_prefix(&prefix)?;
        (entry.source_repo == package.repo
            && (tag == package.version || tag.strip_prefix('v') == Some(package.version.as_str())))
        .then_some(entry.source_url.as_str())
    });
    let page = pages.next().ok_or_else(refused)?;
    if pages.any(|other| other != page) {
        return Err(refused());
    }
    Ok(page)
}

pub(crate) fn open_recorded_release(
    package: &nosblox_core::catalog::Package,
) -> Result<(), String> {
    let page = recorded_release_page(package)?;
    #[cfg(windows)]
    return shell_open(page.to_owned())
        .map_err(|_| "OPEN_FAILED: Windows could not open the release page.".into());
    #[cfg(target_os = "macos")]
    return mac_open(page);
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = page;
        Err("OPEN_UNSUPPORTED: opening the browser is available on Windows and macOS only".into())
    }
}

#[cfg(windows)]
pub(crate) fn open_signer_approval(url: &str) -> Result<(), String> {
    shell_open(signer_approval_url(url)?.to_string())
}

/// Hands an admitted `lightning:` invoice to the PC's wallet app with the Shell
/// "open" verb: no command interpreter, no arguments, no working directory. The
/// browser texts of `shell_open` are never shown for it.
#[cfg(windows)]
pub(crate) fn open_wallet(uri: &str) -> Result<(), String> {
    shell_open(wallet_uri(uri)?.to_string()).map_err(|_| wallet_open_failed())
}

#[cfg(windows)]
fn shell_open(target: String) -> Result<(), String> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        System::Com::{
            CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
        },
        UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    };
    let file: Vec<u16> = target.encode_utf16().chain(Some(0)).collect();
    // A short-lived thread of our own: ShellExecute wants COM initialised as a
    // single-threaded apartment, and this thread's apartment is ours to tear down.
    std::thread::Builder::new()
        .name("nosblox-open-page".into())
        .spawn(move || {
            let verb: Vec<u16> = "open".encode_utf16().chain(Some(0)).collect();
            let com = unsafe {
                CoInitializeEx(
                    null(),
                    (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
                )
            };
            let instance = unsafe {
                ShellExecuteW(
                    null_mut(),
                    verb.as_ptr(),
                    file.as_ptr(),
                    null(),
                    null(),
                    SW_SHOWNORMAL,
                )
            };
            if com >= 0 {
                unsafe { CoUninitialize() };
            }
            // ShellExecuteW reports success with a value greater than 32.
            let code = instance as usize;
            if code > 32 {
                Ok(())
            } else {
                Err(format!(
                    "OPEN_FAILED: Windows could not open your browser (code {code}). Open Nexus Mods yourself and search for the file named in the steps"
                ))
            }
        })
        .map_err(|e| format!("OPEN_FAILED: {e}"))?
        .join()
        .map_err(|_| "OPEN_FAILED: the browser could not be opened".to_string())?
}
#[cfg(target_os = "macos")]
pub(crate) fn open_in_browser(url: &str) -> Result<(), String> {
    mac_open(official_page(url)?)
}

#[cfg(target_os = "macos")]
pub(crate) fn open_signer_approval(url: &str) -> Result<(), String> {
    mac_open(signer_approval_url(url)?)
}

/// macOS: `/usr/bin/open` with the admitted `lightning:` invoice as its only argument.
#[cfg(target_os = "macos")]
pub(crate) fn open_wallet(uri: &str) -> Result<(), String> {
    mac_open(wallet_uri(uri)?).map_err(|_| wallet_open_failed())
}

/// macOS: `/usr/bin/open` with the admitted address as its only argument (an
/// `https://` or `lightning:` address cannot read as an option); no shell, no other
/// input.
#[cfg(target_os = "macos")]
fn mac_open(target: &str) -> Result<(), String> {
    use std::process::{Command, Stdio};
    let status = Command::new("/usr/bin/open")
        .arg(target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("OPEN_FAILED: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "OPEN_FAILED: macOS could not open your browser ({status}). Open the address yourself"
        ))
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
pub(crate) fn open_in_browser(url: &str) -> Result<(), String> {
    official_page(url)?;
    Err("OPEN_UNSUPPORTED: opening the browser is available on Windows and macOS only".into())
}

#[cfg(not(any(windows, target_os = "macos")))]
pub(crate) fn open_signer_approval(url: &str) -> Result<(), String> {
    signer_approval_url(url)?;
    Err("OPEN_UNSUPPORTED: opening the browser is available on Windows and macOS only".into())
}

#[cfg(not(any(windows, target_os = "macos")))]
pub(crate) fn open_wallet(uri: &str) -> Result<(), String> {
    wallet_uri(uri)?;
    Err(wallet_open_failed())
}

#[cfg(test)]
#[path = "admit_tests.rs"]
mod tests;
