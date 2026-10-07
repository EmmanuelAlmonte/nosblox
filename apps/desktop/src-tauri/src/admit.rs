//! Admission for values that reach the CLI or the Windows shell from outside the
//! host: file and folder paths the player typed or dropped, component ids from the
//! window, and the official page address read from the CLI's component listing.
//! The window never supplies an address; it can only name a listed component.
use std::path::PathBuf;
#[cfg(not(windows))]
use std::path::{Component, Path};

/// The manually acquired components. The window can name nothing else.
pub(crate) const COMPONENT_IDS: [&str; 2] = ["skse64", "address-library"];
/// Longest path accepted from the window, in UTF-16 units (the Windows maximum).
const MAX_PATH_UNITS: usize = 32_767;
/// The only pages nosblox opens: an official Skyrim Special Edition mod page on Nexus Mods.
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
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        System::Com::{
            CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
        },
        UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    };
    let file: Vec<u16> = official_page(url)?.encode_utf16().chain(Some(0)).collect();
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
#[cfg(not(windows))]
pub(crate) fn open_in_browser(url: &str) -> Result<(), String> {
    official_page(url)?;
    Err("OPEN_UNSUPPORTED: opening the browser is available on Windows only".into())
}

#[cfg(test)]
#[path = "admit_tests.rs"]
mod tests;
