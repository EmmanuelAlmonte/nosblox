//! `nosblox remove <package>` for local-dev ports (ports-m4.md P4.4, P4.6): deletes
//! the built runtime, the launch folder (`active/`) and the imported prepared folder. Saves stay unless the player
//! opts in; session folders (logs) and native approvals always stay.

use super::{
    prepared,
    session::{self, Layout},
};
use crate::{Error, Result, catalog::Package, util};
use serde::Serialize;
use std::{
    fs,
    path::{Path, PathBuf},
};

/// A folder that removal deletes, with what it holds now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemovalTarget {
    /// `runtime`, `active`, `assets`, `saves`, or the name of an earlier leftover folder.
    pub name: String,
    pub path: PathBuf,
    pub files: u64,
    pub bytes: u64,
}

/// What [`remove`] would do now. Read-only.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemovalPlan {
    pub package: String,
    pub remove: Vec<RemovalTarget>,
    /// Folders that stay: saves (unless opted in) and session logs.
    pub keep: Vec<PathBuf>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemovalReport {
    pub package: String,
    pub removed: Vec<RemovalTarget>,
    pub kept: Vec<PathBuf>,
    /// Folders moved aside that could not be deleted; the next removal retries them.
    pub leftovers: Vec<PathBuf>,
}

/// Folders a removal moved aside (`.remove-<id>-<name>`) and could not delete.
const MOVED_PREFIX: &str = ".remove-";

/// The removal plan. Never creates the data folder.
pub fn plan(package: &Package, data_dir: &Path, remove_saves: bool) -> Result<RemovalPlan> {
    session::port_of(package)?;
    let layout = Layout::new(data_dir, &package.id)?;
    plan_in(&layout, remove_saves)
}

fn plan_in(layout: &Layout, remove_saves: bool) -> Result<RemovalPlan> {
    let mut plan = RemovalPlan {
        package: layout.package.clone(),
        remove: vec![],
        keep: vec![],
    };
    let port_dir = layout.port_dir();
    if fs::symlink_metadata(&port_dir).is_err() {
        return Ok(plan);
    }
    let mut names = vec!["runtime", "active", "assets"];
    if remove_saves {
        names.push("saves");
    }
    for name in names {
        if let Some(path) = declared(layout, name)? {
            plan.remove.push(target(name, path)?);
        }
    }
    for path in leftovers(&port_dir)? {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        plan.remove.push(target(&name, path)?);
    }
    let kept: &[&str] = if remove_saves {
        &["sessions"]
    } else {
        &["saves", "sessions"]
    };
    for name in kept {
        if let Some(path) = declared(layout, name)? {
            plan.keep.push(path);
        }
    }
    Ok(plan)
}

/// Deletes the runtime, the launch folder and the prepared folder (and saves when
/// `remove_saves`).
/// Refused while a session runs. Every folder is first moved aside, so a file in
/// use stops the removal before anything is deleted; then the moved folders are
/// deleted, and any that cannot be are reported and retried by the next removal.
pub fn remove(package: &Package, data_dir: &Path, remove_saves: bool) -> Result<RemovalReport> {
    session::port_of(package)?;
    let layout = Layout::new(data_dir, &package.id)?;
    let port_dir = layout.port_dir();
    if fs::symlink_metadata(&port_dir).is_err() {
        return Ok(RemovalReport {
            package: package.id.clone(),
            removed: vec![],
            kept: vec![],
            leftovers: vec![],
        });
    }
    crate::cache::reject_link_chain(&port_dir)?;
    let _lock = util::installation_lock(&port_dir)?;
    if let Some(id) = session::running_session(&layout)? {
        return Err(Error::new(
            "SESSION_RUNNING",
            format!(
                "Session {id} is running; stop it with `nosblox stop {}` first. Nothing was removed",
                layout.package
            ),
        ));
    }
    let plan = plan_in(&layout, remove_saves)?;
    let id = util::unique_id();
    let mut moved: Vec<(PathBuf, PathBuf)> = vec![];
    for target in &plan.remove {
        if target.name.starts_with('.') {
            continue;
        }
        let aside = port_dir.join(format!("{MOVED_PREFIX}{id}-{}", target.name));
        if let Err(error) = prepared::rename_dir(&target.path, &aside) {
            let mut message = format!(
                "{}; a file in it may be in use. Nothing was removed",
                error.message
            );
            for (from, to) in moved.iter().rev() {
                if let Err(undo) = prepared::rename_dir(to, from) {
                    message.push_str(&format!(
                        "; {} stays at {} ({undo})",
                        from.display(),
                        to.display()
                    ));
                }
            }
            return Err(Error::new("PORT_FILES_IN_USE", message));
        }
        moved.push((target.path.clone(), aside));
    }
    let mut left = vec![];
    for (_, aside) in &moved {
        if prepared::remove_tree(aside).is_err() {
            left.push(aside.clone());
        }
    }
    for target in plan.remove.iter().filter(|t| t.name.starts_with('.')) {
        if prepared::remove_tree(&target.path).is_err() {
            left.push(target.path.clone());
        }
    }
    Ok(RemovalReport {
        package: plan.package,
        removed: plan.remove,
        kept: plan.keep,
        leftovers: left,
    })
}

/// `D/ports/<package>/<name>` when it exists, with every component checked for links.
fn declared(layout: &Layout, name: &str) -> Result<Option<PathBuf>> {
    let path = util::safe_join(
        &layout.data_dir,
        &format!("ports/{}/{name}", layout.package),
    )?;
    match fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_dir() => Ok(Some(path)),
        Ok(_) => Err(Error::new(
            "PORT_LAYOUT",
            format!("{} is not a folder; nothing was removed", path.display()),
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// Earlier import leftovers and folders an earlier removal could not delete.
fn leftovers(port_dir: &Path) -> Result<Vec<PathBuf>> {
    let mut found: Vec<PathBuf> = prepared::import_leftovers(port_dir)?
        .into_iter()
        .map(|(_, path)| path)
        .collect();
    for entry in fs::read_dir(port_dir)? {
        let entry = entry?;
        if entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with(MOVED_PREFIX))
            && entry.file_type()?.is_dir()
        {
            found.push(entry.path());
        }
    }
    found.sort();
    Ok(found)
}

/// Counts files and bytes without following links (a link counts as one file).
fn target(name: &str, path: PathBuf) -> Result<RemovalTarget> {
    let (mut files, mut bytes) = (0, 0);
    let mut pending = vec![path.clone()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let meta = fs::symlink_metadata(entry.path())?;
            if meta.is_dir() && !meta.file_type().is_symlink() {
                pending.push(entry.path());
            } else {
                files += 1;
                bytes += meta.len();
            }
        }
    }
    Ok(RemovalTarget {
        name: name.to_owned(),
        path,
        files,
        bytes,
    })
}
