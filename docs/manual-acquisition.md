# Manual component acquisition: next gate

No agent Nexus download, scraping, API key or challenge bypass is used. Emma
downloads these files through her own account. Actual archive filenames, exact
bytes and SHA-256 remain UNRESOLVED until this first legitimate acquisition.
File-page labels were rechecked on 2026-10-05; no download link, account API or
challenge bypass was used. Rounded page sizes are informational, never exact pins.

## SKSE64 for the detected Steam runtime

1. Open the [official SKSE Team Nexus files page](https://www.nexusmods.com/skyrimspecialedition/mods/30379?tab=files), linked by [the SKSE site](https://skse.silverlock.org/).
2. Sign in yourself. Under **Main files**, select **Skyrim Script Extender (SKSE64) Steam**, release **2.3.1**, explicitly compatible with **Skyrim Special Edition 1.7.104 from Steam**.
3. Select **Manual download**. Keep the original **.7z** archive and its downloaded filename. Do not choose GOG, VR, 2.2.6, or a file for another game version.
4. Save the original archive under **C:\Users\emman\Downloads\nosblox-components\** (create that folder yourself). Do not install/extract it into Skyrim. Keep its downloaded filename.

The page's earlier rounded size was 930 KB, not an exact pin. The expected numeric
PE version resource is **0.2.3.1**, established from the [official v2.3.1 resource source](https://github.com/ianpatt/skse64/blob/v2.3.1/skse64_common/skse_version.rc).
The published release label is **2.3.1**. The runtime DLL convention is
skse64_1_7_104.dll, established from official loader/suffix source; the actual
archive member and loader resource are checked before accepting a pin.

## Address Library

1. Open [meh321's official Address Library files page](https://www.nexusmods.com/skyrimspecialedition/mods/32444?tab=files).
2. Sign in yourself. Under **Main files**, select **Address Library All in One (1.7.104.0) v13**. This current label replaces the older "All in one (Anniversary Edition)" wording and covers the detected runtime.
3. Select **Manual download**. Keep the complete original archive and filename unchanged. Do not choose the **Offsets** lookup file or old **1.7.99** version.
4. Save the original archive in **C:\Users\emman\Downloads\nosblox-components\**. Do not install/extract it into Skyrim. Keep its downloaded filename.

The page's earlier rounded size was 6.3 MB, not a pinned exact size. The reader
must find the actual matching versionlib database and validate its AE format,
runtime version, target module and pointer width before recording a pin.

## Import and record provenance

Run these from **C:\Users\emman\Documents\EmmaWorkShop\nosblox** using each
original filename and the real download date. Or supply both full paths/date so
the agent can import them:

```powershell
.\target\debug\nosblox.exe components import skse64 --file "C:\Users\emman\Downloads\nosblox-components\<original SKSE filename>.7z" --establish-pin --acquired-on YYYY-MM-DD
.\target\debug\nosblox.exe components import address-library --file "C:\Users\emman\Downloads\nosblox-components\<original Address Library filename>" --establish-pin --acquired-on YYYY-MM-DD
```

Use the real date, not a guessed one. These commands re-detect Skyrim, read the
archives without executing their programs, measure filename/bytes/SHA-256, record
**acquired by Emma / official source page / date**, verify the content cache and
save source-manifest pins and exact member operations. Review and locally commit
those changes. Later acquisitions must match all three pinned fields; they never
silently repin. Both components use this same generic manual path.

None of this approves a write to Skyrim or a game launch. After both real archives
are verified, prepare the complete plan. Emma must make an external Skyrim folder
backup before the separate first-write approval request. Launch needs its own exact
command approval and Emma's playtest. No live acceptance is claimed before those.
