//! Read-only UI previews and confirmation binding. Execution remains in the existing engine.
use super::*;

pub(crate) fn cached_pin(data: &Path, hash: &str, size: u64) -> Result<Option<PathBuf>> {
    if !data.join("cache").exists() {
        return Ok(None);
    }
    let path = util::safe_join(&data.join("cache"), hash)?;
    if !path.exists() {
        return Ok(None);
    }
    util::reject_link(&path)?;
    if fs::metadata(&path)?.len() != size || util::sha256_file(&path)? != hash {
        return Err(Error::new(
            "CACHE_CORRUPT",
            "Cached artifact differs from its pin",
        ));
    }
    Ok(Some(path))
}

// The engine's durable digest includes random transaction/temp names. UI confirmation
// instead binds every stable intent field, including the tree baseline and pre-images.
pub(crate) fn plan_digest(plan: &Plan) -> Result<String> {
    let mut value = serde_json::to_value(plan)?;
    value["transaction_id"] = Value::Null;
    value["transaction_started_ns"] = Value::Null;
    for entry in value["writes"].as_array_mut().unwrap() {
        entry["temp_path"] = Value::Null;
    }
    Ok(util::sha256(&serde_json::to_vec(&value)?))
}
pub(crate) fn check_digest(expected: &str, actual: Option<&str>) -> Result<()> {
    if !util::valid_hash(expected) || actual != Some(expected) {
        return Err(Error::new(
            "PLAN_CHANGED",
            "The installation plan changed or is incomplete. Review a fresh plan and confirm again; no installation or approval writes were made.",
        ));
    }
    Ok(())
}

pub(crate) fn preview(
    catalog: &Path,
    engine: &Engine,
    id: &str,
    path: Option<&Path>,
    full: bool,
) -> Result<(Value, Plan)> {
    require_skycraft(id)?;
    let raw: Value = util::read_json(&catalog.join("manifests/skycraft.json"))?;
    // Unresolved pins can be displayed, but never produce an installable digest.
    let validation = Package::from_value(raw.clone());
    if let Err(ref error) = validation
        && error.code != "UNRESOLVED"
    {
        return Err(Error::new(error.code, error.message.clone()));
    }
    let package: Package = serde_json::from_value(raw)?;
    let spec = package
        .passthrough
        .as_ref()
        .ok_or_else(|| Error::new("INVALID_MANIFEST", "SkyCraft must be passthrough"))?;
    let root = if let Some(path) = path {
        path.canonicalize()?
    } else {
        let copies: Vec<_> = detect::discover_steam(engine.steam_roots())?
            .installations
            .into_iter()
            .filter(|i| i.app_id == "489830")
            .collect();
        if copies.len() != 1 {
            return Err(Error::new(
                "GAME_PATH",
                "Exactly one Skyrim installation is required",
            ));
        }
        copies[0].install_path.canonicalize()?
    };
    engine.check_install_target(id, &root)?;
    let mut missing = Vec::new();
    if let Err(error) = select_game(Some(&root), engine.steam_roots()) {
        missing.push(error.to_string());
    }
    // Same in-place decision as install, so an unchanged folder yields the same digest.
    let presence = setup::component_presence(&package, &root)?;
    let kept = setup::kept_components(&presence);
    let specs = setup::manual_specs(catalog)?;
    for manual in &specs {
        match manual.pin {
            None => missing.push(format!(
                "{}: pin unresolved; establish separately with Emma",
                manual.id
            )),
            Some(_) if kept.contains(&manual.id) => {}
            Some(ref pin) if cached_pin(&engine.data_dir, &pin.sha256, pin.size)?.is_none() => {
                missing.push(format!("{}: check the original manual file", manual.id))
            }
            Some(_) => {}
        }
    }
    let mut downloads = Vec::new();
    let mut archives = BTreeMap::new();
    for artifact in &package.artifacts {
        if !util::valid_hash(&artifact.sha256) || kept.contains(&artifact.id) {
            continue;
        }
        let size = artifact.size.resolved()?;
        if let Some(file) = cached_pin(&engine.data_dir, &artifact.sha256, size)? {
            let format = match artifact.format.as_str() {
                "zip" => ArchiveFormat::Zip,
                "7z" => ArchiveFormat::SevenZip,
                _ => return Err(Error::new("ARCHIVE_FORMAT", "Unknown archive format")),
            };
            archives.insert(
                artifact.id.clone(),
                components::read_archive(&file, format)?,
            );
        } else if artifact.acquisition == "direct" {
            downloads.push(json!({"filename":artifact.filename,"size":size,"source_url":artifact.source_url,"sha256":artifact.sha256}));
        }
    }
    let mut descriptors = Vec::new();
    let mut sources = BTreeMap::new();
    for op in &spec.operations {
        match op {
            Operation::ExtractTo {
                artifact,
                destination,
                members,
                ..
            } => {
                for member in members {
                    descriptors.push((
                        format!("{destination}/{}", member.destination),
                        member.size,
                        member.sha256.clone(),
                        artifact.clone(),
                    ));
                }
            }
            Operation::Copy { artifact, .. } if kept.contains(artifact) => {}
            Operation::Copy {
                artifact,
                member,
                destination,
                sha256,
                ..
            } => {
                if let Some(file) = archives
                    .get(artifact)
                    .and_then(|files| files.iter().find(|f| f.path == *member))
                {
                    if file.sha256 != *sha256 {
                        return Err(Error::new("PIN_MISMATCH", "Component member hash changed"));
                    }
                    descriptors.push((
                        destination.clone(),
                        file.bytes.len() as u64,
                        sha256.clone(),
                        artifact.clone(),
                    ));
                } else {
                    missing.push(format!(
                        "{artifact}: archive required to enumerate {destination}"
                    ));
                }
            }
            Operation::RequireFile { .. } => {}
        }
    }
    let changes: Vec<_> = descriptors
        .iter()
        .map(|(path, _, _, _)| Change {
            path: path.clone(),
            bytes: vec![0],
        })
        .collect();
    let external = spec
        .external_state
        .iter()
        .map(|s| format!("{}\\{}: {}", s.root, s.path, s.purpose))
        .collect();
    let mut plan = deploy::plan_with_present(
        PlanRequest {
            package_id: &package.id,
            package_version: &package.version,
            game_id: "skyrim-se",
            root: &root,
            game_executable: "SkyrimSE.exe",
            external_state: external,
            full_baseline: full,
        },
        &changes,
        &setup::kept_requirements(&presence),
    )?;
    for (entry, (_, size, hash, artifact)) in plan.writes.iter_mut().zip(&descriptors) {
        entry.size = *size;
        entry.post_sha256 = hash.clone();
        let source = package
            .artifacts
            .iter()
            .find(|a| a.id == *artifact)
            .ok_or_else(|| Error::new("INVALID_MANIFEST", "Unknown operation artifact"))?;
        sources.insert(entry.path.clone(), source.source_url.clone());
    }
    plan.source_artifacts = used_artifacts(&package, &kept);
    plan.native_sources = sources;
    add_kept_sources(&mut plan, &package);
    let store = nosblox_core::trust::TrustStore::new(&engine.data_dir)?;
    // Validate known hashes even while the two acquisition pins remain unresolved.
    let known: Vec<_> = plan
        .source_artifacts
        .iter()
        .map(|a| &a.sha256)
        .chain(plan.writes.iter().map(|w| &w.post_sha256))
        .chain(plan.verified_present.iter().map(|p| &p.sha256))
        .filter(|h| util::valid_hash(h))
        .cloned()
        .collect();
    store.check_hashes(&known)?;
    let mut known_plan = plan.clone();
    known_plan
        .source_artifacts
        .retain(|a| util::valid_hash(&a.sha256));
    let native = store.missing_approvals(&deploy::native_artifacts(&known_plan)?)?;
    let digest = if missing.is_empty() && validation.is_ok() {
        Some(plan_digest(&plan)?)
    } else {
        None
    };
    let view = json!({"package":id,"game_root":root,"digest":digest,"adds":plan.writes.iter().filter(|w|w.pre_sha256.is_none()).map(|w|w.path.clone()).chain(std::iter::once(deploy::OWNER_MARKER.to_owned())).collect::<Vec<_>>(),"overwrites":plan.writes.iter().filter(|w|w.pre_sha256.is_some()).map(|w|&w.path).collect::<Vec<_>>(),"created_directories":plan.created_directories,"external_state":plan.external_state,"missing_components":missing,"required_approvals":{"download":downloads,"native":native},"components":setup::presence_summary(&specs,&presence),"kept_in_place":plan.verified_present.iter().map(|p|&p.path).collect::<Vec<_>>(),"plan":plan});
    Ok((view, plan))
}
