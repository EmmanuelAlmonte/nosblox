//! `fetch <package> --expect-plan <digest> --approve-download [--json]`: the
//! download step, apart from `install` (verification-and-tips.md 2.5).
//!
//! It writes only `<data>/cache` and `<data>/downloads`. It never touches the
//! game folder, writes no approval, report or lineage file, asks for no native
//! consent and installs nothing. It shares the download path of `install`
//! (`acquire`), so a download happens only for an explicitly approved, pinned
//! `direct` artifact.
use super::*;

/// The whole command: the digest check exactly as `install` does it, then the
/// acquisition step.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run(
    catalog: &Path,
    engine: &Engine,
    id: &str,
    game_dir: Option<&Path>,
    full_baseline: bool,
    expect_plan: &str,
    approve_download: bool,
    json: bool,
) -> Result<()> {
    // Compared before anything is acquired. The preview also runs the blocklist
    // check on the plan's hashes and reads the approval store, as for `install`.
    let (view, _) = preview(catalog, engine, id, game_dir, full_baseline)?;
    check_digest(expect_plan, view["digest"].as_str())?;
    let package = resolved_package(catalog)?;
    let root = select_game(game_dir, engine.steam_roots())?;
    // The same in-place decision as `install`: a kept component reads no archive.
    let presence = setup::component_presence(&package, &root)?;
    let kept = setup::kept_components(&presence);
    let cached = artifacts(&package, &kept, &engine.data_dir, approve_download, !json)?;
    print_json(json!({"package": package.id, "state": "downloaded", "cached": cached}))
}

/// The step after the digest check. Order: the blocklist check on every known
/// hash of the package; then each `direct` artifact that is not kept in place
/// uses its cache entry when there is one; an artifact that is not cached needs
/// `approve`. A refusal creates no file and no folder. A `manual` artifact is
/// never requested. Returns every `direct` artifact handled, cached before or
/// downloaded now.
pub(crate) fn artifacts(
    package: &Package,
    kept: &BTreeSet<String>,
    data: &Path,
    approve: bool,
    display: bool,
) -> Result<Vec<Value>> {
    nosblox_core::trust::TrustStore::new(data)?.check_hashes(&known_hashes(package))?;
    let mut direct = Vec::new();
    for artifact in &package.artifacts {
        if artifact.acquisition != "direct" || kept.contains(&artifact.id) {
            continue;
        }
        let size = artifact.size.resolved()?;
        let cached = cached_pin(data, &artifact.sha256, size)?.is_some();
        direct.push((artifact, size, cached));
    }
    if !approve && direct.iter().any(|(_, _, cached)| !cached) {
        for (artifact, size, _) in direct.iter().filter(|(_, _, cached)| !cached) {
            announce_artifact(artifact, *size, display);
        }
        return Err(Error::new("DOWNLOAD_APPROVAL_REQUIRED", DOWNLOAD_REFUSAL));
    }
    let mut handled = Vec::new();
    for (artifact, size, cached) in direct {
        if !cached {
            // The cache folder is created only here, after the approval.
            acquire(artifact, &Cache::new(data)?, data, approve, display)?;
        }
        handled
            .push(json!({"filename": artifact.filename, "size": size, "sha256": artifact.sha256}));
    }
    Ok(handled)
}
