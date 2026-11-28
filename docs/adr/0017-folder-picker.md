# ADR 0017: System folder picker for the game files folder

Date: 2026-11-28. Backlog row LX1 (docs/bo2rust-launcher-review.md, item 2).

Players choose their Black Ops II folder with the system's own folder dialog instead of
typing a path. The typed field stays as the fallback on every platform.

- **macOS:** `/usr/bin/osascript` runs a fixed "choose folder" script. The prompt is one
  of two fixed texts, passed as an argument. No shell, an empty environment, no input.
  No dependency is added.
- **Windows:** `tauri-plugin-dialog` 2.8.4, a Windows-only dependency of the desktop
  crate with default features off. It brings `tauri-plugin-fs` 2.7.1, `tauri-plugin`
  2.7.1 and `rfd` 0.17.2 (4 crates, 243,645 bytes, from crates.io; MIT or Apache-2.0).
  Emma approved the download on 2026-11-28 ("Approve the dialog plugin download for
  Windows", then "Yes, download" after the exact list). Its other Windows dependencies
  were already in the desktop lockfile through tauri.
- Only the Rust command `port_folder_pick` calls the dialog. The page gets no dialog or
  file-system permission (the capability file is unchanged), so the plugin's own
  JavaScript commands stay refused.
- The picked folder is not trusted. `port_folder_pick` only returns it; `port_folder_set`
  admits and saves it as before, and port-status checks the files.

Rejected: a hand-written `SHBrowseForFolderW` call through `windows-sys` (no download,
but older dialog and new unsafe code that cannot be compiled on the Mac); the plugin on
macOS too (the system dialog through osascript needs no new code there).
