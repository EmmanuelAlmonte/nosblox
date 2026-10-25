# ADR 0008: Desktop app runs the nosblox CLI as a child process

Status: accepted and live-tested. Date: 2026-10-06 (Emma: "yes to Tauri
commands, path box, hide the rest"); live use 2026-10-07.
Supersedes the "Rust registers zero commands" rule of
[ADR 0007](0007-desktop-shell.md) and [api-boundary](../ui/api-boundary.md).

## Decision

The Tauri host registers commands for the real SkyCraft lifecycle
(`apps/desktop/src-tauri/src/bridge.rs`). Each one runs the tested `nosblox`
CLI binary as a child process with explicit arguments and `--json`, and parses
its stdout. The desktop host does not depend on `nosblox-core` and does not
re-implement deploy, restore or launch. One code path serves the CLI and the app.

- Spawn: no shell and no command-line string building. On Windows,
  `CreateProcessW` with `PROC_THREAD_ATTRIBUTE_HANDLE_LIST` inherits only NUL
  stdin and the stdout/stderr pipes (`spawn.rs`), with `CREATE_NO_WINDOW`.
  `windows-sys` 0.61.2 is the only added dependency.
- Bounded stdin payload (2026-10-25, ports-m4.md SD9): one command, `launch
  bo2rust --join-stdin`, gets a stdin pipe instead of NUL. The host writes one
  `nosblox-port-join/v1` JSON payload of at most 4 KiB, built from the stored
  invite, then closes the pipe. The payload holds the join code, so it never
  appears in arguments, logs or the webview, and the desktop writes no secret
  file. The CLI refuses a larger or non-JSON payload, and never prompts in this mode.
- CLI location: `NOSBLOX_CLI`, else next to the app, else (debug builds only) the
  workspace `target/debug/nosblox.exe`. `NOSBLOX_STEAM_ROOT` and
  `NOSBLOX_DATA_DIR` take effect only in debug builds, for fixtures.
- Confirmation: the UI shows `plan --json`; `install --expect-plan <digest>`
  refuses with PLAN_CHANGED and no writes if the plan changed (the digest is a
  SHA-256 of the canonical plan without transaction id and temp paths). Download
  and native-hash approvals are explicit UI checkboxes that map to the CLI flags.
  `--json` modes never prompt. The host never adds consent flags on its own.
- Errors keep the CLI's code and message. Elevated processes are refused by the CLI.
- Frontend: `TauriApi` uses `window.__TAURI__.core.invoke` (`withGlobalTauri`),
  with no `@tauri-apps/api` import. The browser dev server keeps `MockApi`.
  `features.ts` hides every feature without a real backend in the Tauri window.
- Easy setup (2026-10-07): `components list/scan/import --json`, an allowlisted
  Nexus page opener (ShellExecuteW, manifest URL only) and drag-drop path admission
  (absolute local paths only). Files are accepted only by pinned size and SHA-256.

## Consequences

The CLI's JSON is the contract; changing it needs matching bridge and TS tests.
Release bundling of the CLI and catalog is not designed yet. Process start cost
per command is accepted. Live: the CLI path was used for the 2026-10-07
acceptance; the native window's Get button and drag-drop are not yet live-tested.
