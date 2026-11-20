// STUB for lane HX11; the real module comes from lane HX10 at merge
//! The player's own files (hub-redesign.md D6). This stub keeps only the one
//! function the pinned-release launcher calls, and it never finds a file, so a
//! `{user-file:<id>}` argument always fails closed until HX10 lands.

use crate::{Error, Result, catalog::AcceptedFile};
use std::path::{Path, PathBuf};

/// The absolute path of the player's verified file for `user_file_id`, or
/// `USER_FILE_MISSING`. Stub: always `USER_FILE_MISSING`.
pub fn verified_path(
    data_root: &Path,
    package_id: &str,
    user_file_id: &str,
    accepted: &[AcceptedFile],
) -> Result<PathBuf> {
    let _ = (data_root, accepted);
    Err(Error::new(
        "USER_FILE_MISSING",
        format!("No verified file for {package_id} {user_file_id}; choose your file first"),
    ))
}
