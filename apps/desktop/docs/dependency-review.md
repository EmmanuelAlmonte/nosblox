# First dependency approval

Prepared 2026-10-05; Emma approved this exact set before installation that day.
Registry metadata and Cargo index resolution only were read before approval.
The installed package count, measured downloads and results are in report.md.

## npm (all exact)

| Package | Version | Purpose |
|---|---|---|
| react | 19.2.4 | UI components and state |
| react-dom | 19.2.4 | Browser renderer |
| @tauri-apps/cli | 2.12.1 | Local desktop development CLI |
| vite | 7.3.1 | Frontend development and bundling |
| typescript | 5.9.3 | Strict type checking; conservative compiler compatible with lint tooling |
| @types/react | 19.3.0 | React types |
| @types/react-dom | 19.3.0 | Renderer types |
| eslint | 9.39.2 | Static checks |
| @eslint/js | 9.39.2 | Recommended JavaScript lint rules |
| typescript-eslint | 8.71.1 | TypeScript parsing and lint rules |
| vitest | 4.0.18 | API, state machine and payment policy tests |

No Tauri frontend API package or plugins. No global installation.
Dependencies of these packages are included in this approval set; exact npm
transitives will be recorded in package-lock.json after approval.

## Rust

Exact direct crates: tauri 2.12.1, tauri-build 2.7.1. Defaults use the Wry desktop
runtime. No plugins. The independent src-tauri/Cargo.lock records the full
resolved set (416 registry packages across all supported platforms).
Review that file for every exact crate/version/checksum. It was produced by
cargo generate-lockfile, which resolved index metadata and did not fetch crates.
Cargo check will fetch only required packages for the Windows target.

## Approximate downloads

Budget: npm 35–70 MB compressed including the platform CLI; Cargo 60–120 MB
compressed for Windows (cache dependent); three font files plus licences
approximately 1–2 MB from the official Google Fonts repository. Combined estimate:
100–190 MB. This is an estimate, not measured traffic. No toolchain/system download.

MSVC Build Tools and WebView2 154.0.4258.53 were found. No missing system components.
The first Tauri window received separate approval and opened; Emma accepted its layout and flow.
