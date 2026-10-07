//! Easy setup for the manual prerequisites: component guidance, finding and
//! importing verified downloads, wrong-file diagnosis and reuse of files the
//! player already installed. Pins are the only authority; nothing is downloaded.
use super::*;
use nosblox_core::{
    deploy::PresentRequirement,
    setup::{self, Location, Presence, Source},
};

/// Every manual component record, pinned or not.
pub(crate) fn manual_specs(catalog: &Path) -> Result<Vec<ManualSpec>> {
    component_records(catalog)?["components"]
        .as_array()
        .ok_or_else(|| Error::new("INVALID_MANIFEST", "Missing components"))?
        .iter()
        .map(manual_spec)
        .collect()
}

/// The reviewed package, deserialized without admission so read-only views
/// still work while a pin is unresolved.
fn raw_package(catalog: &Path) -> Result<Package> {
    Ok(serde_json::from_value(util::read_json(
        &catalog.join("manifests/skycraft.json"),
    )?)?)
}

/// Compares every manual component's reviewed target files with the game folder.
pub(crate) fn component_presence(
    package: &Package,
    root: &Path,
) -> Result<BTreeMap<String, Presence>> {
    let mut result = BTreeMap::new();
    for artifact in package
        .artifacts
        .iter()
        .filter(|a| a.acquisition == "manual")
    {
        result.insert(
            artifact.id.clone(),
            setup::presence(package, &artifact.id, root)?,
        );
    }
    Ok(result)
}

/// Components whose every target file already has its pinned bytes.
pub(crate) fn kept_components(presence: &BTreeMap<String, Presence>) -> BTreeSet<String> {
    presence
        .iter()
        .filter(|(_, p)| p.satisfied())
        .map(|(id, _)| id.clone())
        .collect()
}

/// Kept-in-place files in one fixed order (component id, then reviewed
/// operation order), so preview and install produce the same plan digest.
pub(crate) fn kept_requirements(presence: &BTreeMap<String, Presence>) -> Vec<PresentRequirement> {
    presence
        .values()
        .filter(|p| p.satisfied())
        .flat_map(|p| p.requirements.iter().cloned())
        .collect()
}

/// Best effort: the single discovered Skyrim folder, without the version gate.
/// Only used for informational "already installed" flags.
fn discovered_root(engine: &Engine) -> Option<PathBuf> {
    let copies: Vec<_> = detect::discover_steam(engine.steam_roots())
        .ok()?
        .installations
        .into_iter()
        .filter(|i| i.app_id == "489830")
        .collect();
    match copies.as_slice() {
        [one] => one.install_path.canonicalize().ok(),
        _ => None,
    }
}

fn normalized(path: &str) -> String {
    path.replace('\\', "/").to_ascii_lowercase()
}

/// Relative paths nosblox itself wrote (owns) in `root` under a deployment that
/// is not restored. `None` when the ledgers can't be read.
fn owned_paths(engine: &Engine, root: &Path) -> Option<BTreeSet<String>> {
    let mut owned = BTreeSet::new();
    for ledger in engine.status().ok()? {
        if ledger.state == State::Restored {
            continue;
        }
        let same_root = ledger
            .plan
            .game_root
            .canonicalize()
            .map_or(ledger.plan.game_root == root, |r| r == root);
        if same_root {
            owned.extend(ledger.plan.writes.iter().map(|w| normalized(&w.path)));
        }
    }
    Some(owned)
}

/// In-place state for the informational views (list, scan).
struct PresenceView {
    presence: BTreeMap<String, Presence>,
    /// Satisfied components whose files nosblox installed itself (owned ledger
    /// writes that uninstall removes), or whose ownership can't be read.
    installed_by_nosblox: BTreeSet<String>,
}

impl PresenceView {
    /// Kept in place: every file matches and it is the player's own copy.
    fn in_place(&self, id: &str) -> bool {
        self.presence.get(id).is_some_and(Presence::satisfied)
            && !self.installed_by_nosblox.contains(id)
    }
}

/// Files nosblox installed itself match their pins too, but they are owned
/// ledger writes, so they never count as the player's own copy. When the
/// ledgers can't be read, nothing is reported as kept in place.
fn presence_view(catalog: &Path, engine: &Engine) -> PresenceView {
    let mut view = PresenceView {
        presence: BTreeMap::new(),
        installed_by_nosblox: BTreeSet::new(),
    };
    let Some(root) = discovered_root(engine) else {
        return view;
    };
    view.presence = raw_package(catalog)
        .and_then(|package| component_presence(&package, &root))
        .unwrap_or_default();
    let owned = owned_paths(engine, &root);
    for (id, value) in &view.presence {
        let mine = owned.as_ref().is_none_or(|owned| {
            value
                .requirements
                .iter()
                .any(|r| owned.contains(&normalized(&r.path)))
        });
        if value.satisfied() && mine {
            view.installed_by_nosblox.insert(id.clone());
        }
    }
    view
}

fn cached(engine: &Engine, spec: &ManualSpec) -> Result<bool> {
    Ok(match &spec.pin {
        Some(pin) => cached_pin(&engine.data_dir, &pin.sha256, pin.size)?.is_some(),
        None => false,
    })
}

/// `components list --json`: the registry records plus title, expected file,
/// cache and in-place state and plain guidance.
pub(crate) fn list_json(catalog: &Path, engine: &Engine) -> Result<Value> {
    let mut records = component_records(catalog)?;
    let presence = presence_view(catalog, engine);
    for record in records["components"]
        .as_array_mut()
        .ok_or_else(|| Error::new("INVALID_MANIFEST", "Missing components"))?
    {
        let spec = manual_spec(record)?;
        let is_cached = cached(engine, &spec)?;
        let mine = presence.installed_by_nosblox.contains(&spec.id);
        let here = presence.presence.get(&spec.id).filter(|_| !mine);
        record["title"] = setup::title(&spec).into();
        record["expected_filename"] = json!(spec.pin.as_ref().map(|p| &p.filename));
        record["size"] = json!(spec.pin.as_ref().map(|p| p.size));
        record["sha256"] = json!(spec.pin.as_ref().map(|p| &p.sha256));
        record["cached"] = is_cached.into();
        // Earlier name of `cached`, kept for existing callers.
        record["verified"] = is_cached.into();
        record["satisfied_in_place"] = presence.in_place(&spec.id).into();
        // Installed from the nosblox cache by a deployment uninstall removes.
        record["installed_by_nosblox"] = mine.into();
        record["in_place"] = match here {
            Some(p) => {
                json!({"total":p.total,"matching":p.matching,"different":p.different,"missing":p.missing,"note":p.note(setup::title(&spec))})
            }
            None => Value::Null,
        };
        record["guide"] = serde_json::to_value(setup::guide(&spec))?;
    }
    Ok(records)
}

fn display_name(specs: &[ManualSpec], id: &str) -> String {
    specs
        .iter()
        .find(|s| s.id == id)
        .map(|s| setup::title(s).to_owned())
        .unwrap_or_else(|| id.to_owned())
}

/// `components import`: identifies the file by pinned size and SHA-256 (any
/// filename), runs the archive sanity checks and caches it. A file that is not
/// a pinned archive fails with a stable diagnosis code and a plain message.
pub(crate) fn import(
    catalog: &Path,
    engine: &Engine,
    id: Option<&str>,
    file: &Path,
) -> Result<Value> {
    let specs = manual_specs(catalog)?;
    if let Some(id) = id
        && !specs.iter().any(|s| s.id == id)
    {
        return Err(Error::new(
            "UNKNOWN_COMPONENT",
            format!("{id} is not a listed component"),
        ));
    }
    let pinned: Vec<ManualSpec> = specs.iter().filter(|s| s.pin.is_some()).cloned().collect();
    if pinned.is_empty() || id.is_some_and(|id| !pinned.iter().any(|s| s.id == id)) {
        return Err(Error::new(
            "UNRESOLVED",
            "This component has no recorded pin yet; its first acquisition is established separately with --establish-pin",
        ));
    }
    // Unreadable files fall through to the diagnosis, which explains them.
    let identified = setup::identify(file, &pinned).unwrap_or_default();
    let Some(spec) = identified else {
        let diagnosis = setup::diagnose(file, &pinned);
        if let Some(id) = id
            && diagnosis
                .component
                .as_deref()
                .is_some_and(|other| other != id)
        {
            return Err(Error::new(
                "WRONG_FILE",
                format!(
                    "This file is for {}, not {}. {}",
                    display_name(&specs, diagnosis.component.as_deref().unwrap_or_default()),
                    display_name(&specs, id),
                    diagnosis.message
                ),
            ));
        }
        return Err(diagnosis.into_error());
    };
    if let Some(id) = id
        && spec.id != id
    {
        return Err(Error::new(
            "WRONG_FILE",
            format!(
                "This is the verified {} file, not {}. Add it to the {} step instead, or add it without choosing a step.",
                setup::title(spec),
                display_name(&specs, id),
                setup::title(spec)
            ),
        ));
    }
    let pin = spec.pin.clone().unwrap();
    let members = components::verify_manual(spec, file)?;
    let selected = component_operations(spec, &members)?;
    let _lock = engine.lock()?;
    let cache = Cache::new(&engine.data_dir)?.import(file, &pin)?;
    let mut records = component_records(catalog)?;
    if let Some(record) = records["components"]
        .as_array_mut()
        .and_then(|list| list.iter_mut().find(|v| v["id"] == spec.id.as_str()))
    {
        record["pin"] = serde_json::to_value(&pin)?;
    }
    let format = archive_format(Path::new(&pin.filename))?;
    // Read-only for the catalog unless the package record lacks this pin.
    let recorded = record_pin(catalog, &records, &spec.id, &pin, format, &selected, false)?;
    let renamed = file.file_name().and_then(|n| n.to_str()) != Some(pin.filename.as_str());
    Ok(
        json!({"component":spec.id,"cached":true,"source_path":file,"renamed":renamed,"pin":pin,"cache":cache,"sanity":"passed","planned_members":selected,"manifests_changed":recorded,"note":if recorded {"Pin recorded in source manifest; review and locally commit the manifest changes."} else {"File matches the recorded pin and is in the cache. Source manifests were not changed."}}),
    )
}

/// `components scan`: looks for verified downloads in the usual places and
/// explains related files that are not. With `import`, matches are cached.
pub(crate) fn scan(
    catalog: &Path,
    engine: &Engine,
    dirs: &[PathBuf],
    import_found: bool,
) -> Result<Value> {
    if dirs.len() > setup::MAX_EXTRA_DIRS {
        return Err(Error::new(
            "SCAN_LIMIT",
            format!("Pass at most {} extra folders", setup::MAX_EXTRA_DIRS),
        ));
    }
    let mut locations = setup::default_locations();
    for dir in dirs {
        if !setup::is_local_path(dir) {
            return Err(Error::new(
                "PATH_REQUIRED",
                "Extra scan folders must be absolute paths on a local drive (no network shares)",
            ));
        }
        locations.push(Location::new(Source::Dir, dir.clone()));
    }
    let specs = manual_specs(catalog)?;
    let pinned: Vec<ManualSpec> = specs.iter().filter(|s| s.pin.is_some()).cloned().collect();
    let report = setup::scan(&locations, &pinned);
    let presence = presence_view(catalog, engine);
    // Already cached components are never re-verified or re-imported, so a
    // repeated watch scan stays cheap and takes the lock only for new work.
    let mut already = BTreeSet::new();
    for spec in &specs {
        if cached(engine, spec)? {
            already.insert(spec.id.clone());
        }
    }
    let needs_import = import_found && report.found.iter().any(|f| !already.contains(&f.component));
    let _lock = if needs_import {
        Some(engine.lock()?)
    } else {
        None
    };
    let mut items = Vec::new();
    for spec in &specs {
        let found = report.found.iter().find(|f| f.component == spec.id);
        let mut imported = false;
        let mut import_error = Value::Null;
        if import_found
            && !already.contains(&spec.id)
            && let (Some(found), Some(pin)) = (found, &spec.pin)
        {
            let result = components::verify_manual(spec, &found.path)
                .and_then(|_| Cache::new(&engine.data_dir)?.import(&found.path, pin));
            match result {
                Ok(_) => imported = true,
                Err(error) => import_error = error.to_string().into(),
            }
        }
        items.push(json!({
            "id": spec.id,
            "cached": cached(engine, spec)?,
            "satisfied_in_place": presence.in_place(&spec.id),
            "found": found.map(|f| json!({"path": f.path, "source": f.source})),
            "imported": imported,
            "import_error": import_error,
        }));
    }
    Ok(json!({
        "components": items,
        "diagnoses": report.diagnoses,
        "searched": report.searched,
    }))
}

/// Plan-view summary of each manual component's in-place state.
pub(crate) fn presence_summary(
    specs: &[ManualSpec],
    presence: &BTreeMap<String, Presence>,
) -> Vec<Value> {
    presence
        .iter()
        .map(|(id, p)| {
            let name = display_name(specs, id);
            json!({"id":id,"title":name,"satisfied_in_place":p.satisfied(),"total":p.total,"matching":p.matching,"different":p.different,"missing":p.missing,"note":p.note(&name)})
        })
        .collect()
}
